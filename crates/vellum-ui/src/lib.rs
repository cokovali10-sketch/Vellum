//! Loopback-only (`127.0.0.1`) Glassmorphism Knowledge & Task OS UI for Vellum v2.0.
//!
//! Features:
//! - Interactive Markdown page reader & editor with atomic save (`POST /api/page`)
//! - Live Linear-style Kanban task board (`GET /api/tasks`, `POST /api/task`, `POST /api/task/move`)
//! - Interactive SVG backlink graph (`GET /api/backlinks`)
//! - Instant `Ctrl+K` / `Cmd+K` BM25 search palette (`GET /api/search?q=...`)
//! - Zero external dependencies, zero CDN assets, XSS-safe escaping.

use std::io::{Read, Write};
use std::net::TcpListener;
use vellum_core::{json_escape, Priority, TaskStatus};
use vellum_markdown::{parse_markdown_page, serialize_markdown_page};
use vellum_search::SearchIndex;
use vellum_storage::Vault;
use vellum_tasks::TaskBoard;

const MAX_REQ_BYTES: usize = 256 * 1024;

/// Serve the Vellum v2.0 Glassmorphism Workspace UI on `127.0.0.1:<port>`.
pub fn serve_ui(vault: &Vault, port: u16) -> Result<(), String> {
    let addr = format!("127.0.0.1:{}", port);
    let listener = TcpListener::bind(&addr).map_err(|e| format!("bind {}: {}", addr, e))?;
    eprintln!(
        "[vellum-ui] v2.0 serving vault '{}' at http://{}",
        vault.root_path().display(),
        addr
    );
    for stream in listener.incoming().flatten() {
        let mut s = stream;
        let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(3)));
        let _ = s.set_write_timeout(Some(std::time::Duration::from_secs(3)));
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match s.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if buf.len() >= MAX_REQ_BYTES {
                        break;
                    }
                    if let Some(hdr_end) = find_header_end(&buf) {
                        let hdr = String::from_utf8_lossy(&buf[..hdr_end]);
                        let content_len = hdr
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                if k.trim().eq_ignore_ascii_case("content-length") {
                                    v.trim().parse::<usize>().ok()
                                } else {
                                    None
                                }
                            })
                            .unwrap_or(0);
                        if buf.len() >= hdr_end + 4 + content_len {
                            break;
                        }
                    }
                }
                Err(_) => break,
            }
        }
        if buf.is_empty() {
            continue;
        }
        let req = String::from_utf8_lossy(&buf);
        let first_line = req.lines().next().unwrap_or("");
        let mut parts = first_line.split_whitespace();
        let method = parts.next().unwrap_or("GET");
        let path = parts.next().unwrap_or("/");
        let body = req.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
        let headers = req.split_once("\r\n\r\n").map(|(h, _)| h).unwrap_or(&req);
        let (status, content_type, resp_body) =
            if method == "POST" && !is_allowed_origin(headers, port) {
                (
                    "403 Forbidden",
                    "application/json",
                    "{\"error\":\"cross-origin request blocked\"}".to_string(),
                )
            } else {
                dispatch(vault, method, path, body)
            };
        let resp = format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{}",
            status,
            content_type,
            resp_body.len(),
            resp_body
        );
        let _ = s.write_all(resp.as_bytes());
        let _ = s.flush();
    }
    Ok(())
}

/// Allow loopback-only `Origin` headers (or absent `Origin` from non-browser CLI tools).
pub fn is_allowed_origin(headers: &str, port: u16) -> bool {
    let origin = headers.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        if k.trim().eq_ignore_ascii_case("origin") {
            Some(v.trim())
        } else {
            None
        }
    });
    match origin {
        None => true,
        Some(o) => {
            o == format!("http://127.0.0.1:{}", port) || o == format!("http://localhost:{}", port)
        }
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

/// Dispatch an HTTP request against `vault` (testable without sockets).
pub fn dispatch(
    vault: &Vault,
    method: &str,
    raw_path: &str,
    body: &str,
) -> (&'static str, &'static str, String) {
    let (path, query) = raw_path.split_once('?').unwrap_or((raw_path, ""));
    let tasks_path = vault.meta_dir().join("tasks.tsv");

    match (method, path) {
        ("GET", "/") | ("GET", "/index.html") => (
            "200 OK",
            "text/html; charset=utf-8",
            index_html().to_string(),
        ),
        ("GET", "/api/pages") => {
            let pages = vault.list_pages().unwrap_or_default();
            let items: Vec<String> = pages
                .iter()
                .map(|p| {
                    format!(
                        "{{\"slug\":\"{}\",\"title\":\"{}\",\"blocks\":{},\"links\":{}}}",
                        json_escape(&p.slug),
                        json_escape(&p.title),
                        p.blocks.len(),
                        p.links.len()
                    )
                })
                .collect();
            (
                "200 OK",
                "application/json",
                format!("{{\"pages\":[{}]}}", items.join(",")),
            )
        }
        ("GET", "/api/page") => {
            let slug = query_param(query, "slug").unwrap_or_default();
            match vault.load_page(&slug) {
                Ok(p) => (
                    "200 OK",
                    "application/json",
                    format!(
                        "{{\"slug\":\"{}\",\"title\":\"{}\",\"markdown\":\"{}\"}}",
                        json_escape(&p.slug),
                        json_escape(&p.title),
                        json_escape(&serialize_markdown_page(&p))
                    ),
                ),
                Err(e) => (
                    "404 Not Found",
                    "application/json",
                    format!("{{\"error\":\"{}\"}}", json_escape(&e.to_string())),
                ),
            }
        }
        ("POST", "/api/page") => {
            let title = extract_json_str(body, "title").unwrap_or_default();
            let md = extract_json_str(body, "markdown").unwrap_or_default();
            if title.trim().is_empty() {
                return (
                    "400 Bad Request",
                    "application/json",
                    "{\"error\":\"title required\"}".to_string(),
                );
            }
            let page = parse_markdown_page(&title, &md);
            match vault.save_page(&page) {
                Ok(_) => (
                    "200 OK",
                    "application/json",
                    format!(
                        "{{\"ok\":true,\"slug\":\"{}\",\"title\":\"{}\"}}",
                        json_escape(&page.slug),
                        json_escape(&page.title)
                    ),
                ),
                Err(e) => (
                    "500 Internal Server Error",
                    "application/json",
                    format!("{{\"error\":\"{}\"}}", json_escape(&e.to_string())),
                ),
            }
        }
        ("GET", "/api/tasks") => {
            let board = TaskBoard::load_tsv(&tasks_path, "VEL");
            let items: Vec<String> = board
                .tasks
                .values()
                .map(|t| {
                    format!(
                        "{{\"key\":\"{}\",\"title\":\"{}\",\"status\":\"{}\",\"priority\":\"{}\"}}",
                        json_escape(&t.key),
                        json_escape(&t.title),
                        t.status.as_str(),
                        t.priority.as_str()
                    )
                })
                .collect();
            (
                "200 OK",
                "application/json",
                format!(
                    "{{\"completion_pct\":{:.1},\"tasks\":[{}]}}",
                    board.completion_pct(),
                    items.join(",")
                ),
            )
        }
        ("POST", "/api/task") => {
            let title = extract_json_str(body, "title").unwrap_or_default();
            let prio = extract_json_str(body, "priority")
                .and_then(|s| Priority::parse(&s))
                .unwrap_or(Priority::Medium);
            if title.trim().is_empty() {
                return (
                    "400 Bad Request",
                    "application/json",
                    "{\"error\":\"title required\"}".to_string(),
                );
            }
            let mut board = TaskBoard::load_tsv(&tasks_path, "VEL");
            let task = board.create(title, prio);
            if let Err(e) = board.save_tsv(&tasks_path) {
                return (
                    "500 Internal Server Error",
                    "application/json",
                    format!("{{\"error\":\"{}\"}}", json_escape(&e)),
                );
            }
            (
                "200 OK",
                "application/json",
                format!("{{\"ok\":true,\"key\":\"{}\"}}", json_escape(&task.key)),
            )
        }
        ("POST", "/api/task/move") => {
            let key = extract_json_str(body, "key").unwrap_or_default();
            let Some(status) = extract_json_str(body, "status").and_then(|s| TaskStatus::parse(&s))
            else {
                return (
                    "400 Bad Request",
                    "application/json",
                    "{\"error\":\"invalid status\"}".to_string(),
                );
            };
            let mut board = TaskBoard::load_tsv(&tasks_path, "VEL");
            if !board.set_status(&key, status) {
                return (
                    "404 Not Found",
                    "application/json",
                    "{\"error\":\"task not found\"}".to_string(),
                );
            }
            if let Err(e) = board.save_tsv(&tasks_path) {
                return (
                    "500 Internal Server Error",
                    "application/json",
                    format!("{{\"error\":\"{}\"}}", json_escape(&e)),
                );
            }
            ("200 OK", "application/json", "{\"ok\":true}".to_string())
        }
        ("GET", "/api/export") => {
            let pages = vault.list_pages().unwrap_or_default();
            let board = TaskBoard::load_tsv(&tasks_path, "VEL");
            let pages_json: Vec<String> = pages
                .iter()
                .map(|p| {
                    format!(
                        "{{\"slug\":\"{}\",\"title\":\"{}\",\"markdown\":\"{}\"}}",
                        json_escape(&p.slug),
                        json_escape(&p.title),
                        json_escape(&serialize_markdown_page(p))
                    )
                })
                .collect();
            let tasks_json: Vec<String> = board
                .tasks
                .values()
                .map(|t| {
                    format!(
                        "{{\"key\":\"{}\",\"title\":\"{}\",\"status\":\"{}\",\"priority\":\"{}\"}}",
                        json_escape(&t.key),
                        json_escape(&t.title),
                        t.status.as_str(),
                        t.priority.as_str()
                    )
                })
                .collect();
            (
                "200 OK",
                "application/json",
                format!(
                    "{{\"vellum_version\":\"{}\",\"exported_pages\":{},\"exported_tasks\":{},\"pages\":[{}],\"tasks\":[{}]}}",
                    env!("CARGO_PKG_VERSION"),
                    pages.len(),
                    board.tasks.len(),
                    pages_json.join(","),
                    tasks_json.join(",")
                ),
            )
        }
        ("GET", "/api/backlinks") => {
            let map = vault.backlinks().unwrap_or_default();
            let entries: Vec<String> = map
                .iter()
                .map(|(target, srcs)| {
                    let s: Vec<String> = srcs
                        .iter()
                        .map(|x| format!("\"{}\"", json_escape(x)))
                        .collect();
                    format!("\"{}\":[{}]", json_escape(target), s.join(","))
                })
                .collect();
            (
                "200 OK",
                "application/json",
                format!("{{\"backlinks\":{{{}}}}}", entries.join(",")),
            )
        }
        ("GET", "/api/search") => {
            let q = query_param(query, "q").unwrap_or_default();
            let pages = vault.list_pages().unwrap_or_default();
            let mut idx = SearchIndex::default();
            for p in &pages {
                let body_txt: String = p
                    .blocks
                    .iter()
                    .map(|b| b.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                idx.index_doc(&p.slug, &p.title, &body_txt);
            }
            let hits: Vec<String> = idx
                .search(&q, 20)
                .into_iter()
                .map(|h| {
                    format!(
                        "{{\"slug\":\"{}\",\"title\":\"{}\",\"score\":{:.4}}}",
                        json_escape(&h.doc_id),
                        json_escape(&h.title),
                        h.score
                    )
                })
                .collect();
            (
                "200 OK",
                "application/json",
                format!("{{\"hits\":[{}]}}", hits.join(",")),
            )
        }
        _ => (
            "404 Not Found",
            "application/json",
            "{\"error\":\"not found\"}".to_string(),
        ),
    }
}

fn query_param(query: &str, key: &str) -> Option<String> {
    let prefix = format!("{}=", key);
    let raw = query.split('&').find_map(|kv| kv.strip_prefix(&prefix))?;
    Some(percent_decode(&raw.replace('+', " ")))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn extract_json_str(raw: &str, key: &str) -> Option<String> {
    let pat = format!("\"{}\"", key);
    let idx = raw.find(&pat)?;
    let after = raw[idx + pat.len()..]
        .trim_start()
        .strip_prefix(':')?
        .trim_start()
        .strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = after.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(c) => out.push(c),
                None => break,
            },
            c => out.push(c),
        }
    }
    None
}

fn index_html() -> &'static str {
    r##"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Vellum v2.0 — Knowledge &amp; Task OS</title>
<style>
:root{color-scheme:dark;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif}
*{box-sizing:border-box}
body{margin:0;height:100vh;overflow:hidden;background:radial-gradient(circle at 15% 10%,#1e293b,#060a13 60%);color:#e2e8f0;display:grid;grid-template-columns:270px 1fr}
.side{background:rgba(15,23,42,.72);backdrop-filter:blur(18px);border-right:1px solid rgba(255,255,255,.1);padding:18px;display:flex;flex-direction:column;gap:12px}
.brandRow{display:flex;align-items:center;justify-content:space-between}
.brand{font-size:22px;font-weight:800;letter-spacing:-.5px;background:linear-gradient(90deg,#34d399,#22d3ee,#818cf8);-webkit-background-clip:text;color:transparent}
.pill{font-size:11px;padding:2px 8px;border-radius:999px;background:rgba(52,211,153,.14);color:#6ee7b7;border:1px solid rgba(52,211,153,.35)}
.tabs{display:flex;gap:6px}
.tab{flex:1;padding:7px;border-radius:8px;border:1px solid rgba(255,255,255,.1);background:rgba(255,255,255,.03);color:#cbd5e1;font-size:12px;cursor:pointer;font-weight:600}
.tab.active{background:rgba(34,211,238,.18);color:#f8fafc;border-color:#22d3ee}
input,textarea,select{width:100%;padding:9px 12px;border-radius:10px;border:1px solid rgba(255,255,255,.14);background:rgba(255,255,255,.04);color:#f8fafc;outline:none;font-family:inherit}
textarea{font-family:ui-monospace,Consolas,monospace;font-size:13px;line-height:1.55;resize:vertical;min-height:360px}
.btn{padding:8px 14px;border-radius:9px;border:1px solid rgba(52,211,153,.4);background:linear-gradient(135deg,#059669,#0284c7);color:#fff;font-weight:600;font-size:12px;cursor:pointer}
.btn.ghost{background:rgba(255,255,255,.06);border-color:rgba(255,255,255,.14)}
.list{display:flex;flex-direction:column;gap:6px;overflow-y:auto;flex:1}
.item{padding:9px 11px;border-radius:9px;background:rgba(255,255,255,.03);border:1px solid rgba(255,255,255,.07);font-size:13px;cursor:pointer;transition:.15s}
.item:hover{background:rgba(34,211,238,.1);border-color:rgba(34,211,238,.35)}
.main{padding:26px 32px;overflow-y:auto;display:flex;flex-direction:column;gap:16px}
.glass{background:rgba(255,255,255,.04);backdrop-filter:blur(18px);border:1px solid rgba(255,255,255,.11);border-radius:16px;padding:20px 22px}
.row{display:flex;gap:10px;align-items:center}
.sub{color:#94a3b8;font-size:12px}
.kanban{display:grid;grid-template-columns:repeat(4,1fr);gap:12px}
.col{background:rgba(15,23,42,.55);border:1px solid rgba(255,255,255,.08);border-radius:12px;padding:12px;min-height:240px}
.col h4{margin:0 0 10px;font-size:12px;text-transform:uppercase;color:#94a3b8;letter-spacing:.7px}
.card{background:rgba(255,255,255,.05);border:1px solid rgba(255,255,255,.1);border-radius:10px;padding:10px;margin-bottom:8px;font-size:13px}
#toast{position:fixed;bottom:18px;right:18px;background:#065f46;color:#ecfdf5;padding:10px 16px;border-radius:10px;font-size:13px;display:none;border:1px solid #34d399}
</style></head><body>
<aside class="side">
  <div class="brandRow"><div class="brand">Vellum</div><span class="pill">v2.1</span></div>
  <div class="tabs">
    <button id="t-notes" class="tab active" onclick="switchTab('notes')">Notes</button>
    <button id="t-tasks" class="tab" onclick="switchTab('tasks')">Kanban</button>
    <button id="t-graph" class="tab" onclick="switchTab('graph')">Graph</button>
  </div>
  <input id="q" placeholder="Search (Ctrl+K)..." oninput="doSearch(this.value)">
  <div class="row">
    <button class="btn" style="flex:1" onclick="newPage()">+ New</button>
    <button class="btn ghost" onclick="exportVault()">Backup</button>
  </div>
  <div id="pages" class="list"></div>
</aside>
<main class="main">
  <div id="view-notes" class="glass">
    <div class="row" style="margin-bottom:10px">
      <input id="ed-title" placeholder="Page title..." style="font-size:17px;font-weight:700">
      <button class="btn ghost" onclick="insertSlash('/h2')">H2</button>
      <button class="btn ghost" onclick="insertSlash('/todo')">Todo</button>
      <button class="btn ghost" onclick="insertSlash('/code')">Code</button>
      <button class="btn ghost" onclick="insertSlash('/callout')">Callout</button>
      <button class="btn" onclick="savePage()">Save</button>
    </div>
    <div style="display:grid;grid-template-columns:1fr 1fr;gap:14px">
      <textarea id="ed-body" oninput="renderPreview()" placeholder="# Write Markdown, [[WikiLinks]], #tags, - [ ] tasks..."></textarea>
      <div id="preview" style="background:rgba(7,11,20,.55);border:1px solid rgba(255,255,255,.1);border-radius:10px;padding:14px 16px;min-height:360px;overflow-y:auto;line-height:1.6;font-size:14px"></div>
    </div>
    <div id="note-meta" class="sub" style="margin-top:8px">Instant local-first split preview · Click [[WikiLinks]] to jump · Zero cloud lock-in</div>
  </div>
  <div id="view-tasks" class="glass" style="display:none">
    <div class="row" style="margin-bottom:14px">
      <input id="task-title" placeholder="New task title...">
      <select id="task-prio" style="width:130px"><option value="urgent">Urgent</option><option value="high">High</option><option value="medium" selected>Medium</option><option value="low">Low</option></select>
      <button class="btn" onclick="addTask()">+ Task</button>
    </div>
    <div id="kanban-meta" class="sub" style="margin-bottom:10px"></div>
    <div id="kanban" class="kanban"></div>
  </div>
  <div id="view-graph" class="glass" style="display:none">
    <h3 style="margin:0 0 10px">Interactive Backlink Graph</h3>
    <svg id="graph-svg" viewBox="0 0 760 380" style="width:100%;height:380px;background:rgba(7,11,20,.65);border-radius:12px;border:1px solid rgba(255,255,255,.08)"></svg>
    <div class="sub" style="margin-top:8px">Click any node to open it in the editor.</div>
  </div>
</main>
<div id="toast"></div>
<script>
const esc=s=>String(s).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
function toast(m){const t=document.getElementById('toast');t.textContent=m;t.style.display='block';setTimeout(()=>t.style.display='none',2200);}
function switchTab(name){
  ['notes','tasks','graph'].forEach(k=>{
    document.getElementById('view-'+k).style.display=k===name?'block':'none';
    document.getElementById('t-'+k).classList.toggle('active',k===name);
  });
  if(name==='tasks')loadTasks();
  if(name==='graph')loadGraph();
}
async function loadPages(){
  const p=await (await fetch('/api/pages')).json();
  document.getElementById('pages').innerHTML=p.pages.map(x=>`<div class="item" onclick="openPage('${esc(x.slug)}')"><b>${esc(x.title)}</b><div class="sub">${x.blocks} blocks · ${x.links} links</div></div>`).join('')||'<div class="sub">No pages yet</div>';
}
function slugify(s){return String(s).toLowerCase().replace(/[^a-z0-9]+/g,'-').replace(/^-|-$/g,'')||'untitled';}
function renderPreview(){
  const raw=document.getElementById('ed-body').value;
  const html=raw.split('\n').map(l=>{
    const s=esc(l).replace(/\[\[([^\]|]+)(?:\|([^\]]+))?\]\]/g,(_,t,a)=>`<a href="#" style="color:#22d3ee;text-decoration:none;border-bottom:1px dashed #22d3ee" onclick="openPage('${slugify(t)}');return false;">${a||t}</a>`);
    if(l.startsWith('### '))return `<h3 style="margin:8px 0">${s.slice(4)}</h3>`;
    if(l.startsWith('## '))return `<h2 style="margin:10px 0">${s.slice(3)}</h2>`;
    if(l.startsWith('# '))return `<h1 style="margin:10px 0;font-size:20px">${s.slice(2)}</h1>`;
    if(l.startsWith('- [x] ')||l.startsWith('- [X] '))return `<div>☑ <span style="text-decoration:line-through;color:#94a3b8">${s.slice(6)}</span></div>`;
    if(l.startsWith('- [ ] '))return `<div>☐ ${s.slice(6)}</div>`;
    if(l.startsWith('- '))return `<div>• ${s.slice(2)}</div>`;
    if(l.startsWith('> '))return `<blockquote style="border-left:3px solid #34d399;margin:6px 0;padding:4px 10px;color:#cbd5e1;background:rgba(52,211,153,.06)">${s.slice(2)}</blockquote>`;
    return s?`<div>${s}</div>`:`<div style="height:8px"></div>`;
  }).join('');
  document.getElementById('preview').innerHTML=html||'<span class="sub">Live preview...</span>';
}
function insertSlash(cmd){
  const ta=document.getElementById('ed-body');
  const map={'/h2':'\n## Section\n','/todo':'\n- [ ] New task\n','/code':'\n```rust\n// code\n```\n','/callout':'\n> [!NOTE] Important insight\n'};
  ta.value+=(map[cmd]||'');renderPreview();ta.focus();
}
async function exportVault(){
  const r=await (await fetch('/api/export')).json();
  const blob=new Blob([JSON.stringify(r,null,2)],{type:'application/json'});
  const a=document.createElement('a');a.href=URL.createObjectURL(blob);a.download='vellum-backup.json';a.click();
  toast('Exported '+r.exported_pages+' page(s), '+r.exported_tasks+' task(s)');
}
async function openPage(slug){
  switchTab('notes');
  const p=await (await fetch('/api/page?slug='+encodeURIComponent(slug))).json();
  if(p.error){toast(p.error);return;}
  document.getElementById('ed-title').value=p.title;
  document.getElementById('ed-body').value=p.markdown;
  document.getElementById('note-meta').textContent='Opened: '+p.slug+'.md';
  renderPreview();
}
function newPage(){
  switchTab('notes');
  document.getElementById('ed-title').value='';
  document.getElementById('ed-body').value='# New Note\n\nWrite here and link with [[Welcome]] #note\n';
  renderPreview();
  document.getElementById('ed-title').focus();
}
async function savePage(){
  const title=document.getElementById('ed-title').value.trim();
  const markdown=document.getElementById('ed-body').value;
  if(!title){toast('Enter a title');return;}
  const r=await (await fetch('/api/page',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({title,markdown})})).json();
  if(r.ok){toast('Saved '+r.slug+'.md');loadPages();}else{toast(r.error||'Save failed');}
}
async function doSearch(q){
  if(!q.trim()){loadPages();return;}
  const r=await (await fetch('/api/search?q='+encodeURIComponent(q))).json();
  document.getElementById('pages').innerHTML=r.hits.map(h=>`<div class="item" onclick="openPage('${esc(h.slug)}')"><b>${esc(h.title)}</b><div class="sub">BM25 ${h.score.toFixed(2)}</div></div>`).join('')||'<div class="sub">No matches</div>';
}
async function loadTasks(){
  const data=await (await fetch('/api/tasks')).json();
  document.getElementById('kanban-meta').textContent=`Completion: ${data.completion_pct.toFixed(0)}% · ${data.tasks.length} task(s)`;
  const cols=[['todo','Todo'],['in_progress','In Progress'],['in_review','In Review'],['done','Done']];
  document.getElementById('kanban').innerHTML=cols.map(([st,lbl])=>{
    const items=data.tasks.filter(t=>t.status===st);
    return `<div class="col"><h4>${lbl} (${items.length})</h4>`+items.map(t=>`<div class="card"><b>${esc(t.key)}</b> · <span class="sub">${esc(t.priority)}</span><div style="margin:5px 0">${esc(t.title)}</div><div class="row">${cols.filter(c=>c[0]!==st).map(([ns,nl])=>`<button class="btn ghost" style="padding:3px 6px;font-size:10px" onclick="moveTask('${esc(t.key)}','${ns}')">${nl}</button>`).join('')}</div></div>`).join('')+`</div>`;
  }).join('');
}
async function addTask(){
  const title=document.getElementById('task-title').value.trim();
  const priority=document.getElementById('task-prio').value;
  if(!title){toast('Enter task title');return;}
  const r=await (await fetch('/api/task',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({title,priority})})).json();
  if(r.ok){document.getElementById('task-title').value='';toast('Created '+r.key);loadTasks();}
}
async function moveTask(key,status){
  await fetch('/api/task/move',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({key,status})});
  loadTasks();
}
async function loadGraph(){
  const p=(await (await fetch('/api/pages')).json()).pages;
  const bl=(await (await fetch('/api/backlinks')).json()).backlinks||{};
  const nodes=[...new Set([...p.map(x=>x.slug),...Object.keys(bl)])];
  const pos={}; const cx=380, cy=190, rad=Math.min(145, 50+nodes.length*18);
  nodes.forEach((n,i)=>{const a=(2*Math.PI*i)/Math.max(nodes.length,1);pos[n]={x:cx+rad*Math.cos(a),y:cy+rad*Math.sin(a)};});
  let svg='';
  Object.entries(bl).forEach(([tgt,srcs])=>{srcs.forEach(src=>{if(pos[src]&&pos[tgt])svg+=`<line x1="${pos[src].x}" y1="${pos[src].y}" x2="${pos[tgt].x}" y2="${pos[tgt].y}" stroke="#22d3ee" stroke-opacity="0.45" stroke-width="2"/>`;});});
  nodes.forEach(n=>{const q=pos[n];svg+=`<g style="cursor:pointer" onclick="openPage('${esc(n)}')"><circle cx="${q.x}" cy="${q.y}" r="22" fill="#0f172a" stroke="#34d399" stroke-width="2"/><text x="${q.x}" y="${q.y+36}" text-anchor="middle" fill="#e2e8f0" font-size="12" font-family="ui-monospace,Consolas,monospace">${esc(n)}</text></g>`;});
  document.getElementById('graph-svg').innerHTML=svg||'<text x="380" y="195" text-anchor="middle" fill="#94a3b8">Add [[WikiLinks]] to visualize connections</text>';
}
document.addEventListener('keydown',e=>{if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='k'){e.preventDefault();document.getElementById('q').focus();}});
loadPages();
</script></body></html>"##
}

#[cfg(test)]
mod tests {
    use super::*;
    use vellum_core::now_ms;

    #[test]
    fn supports_page_save_task_lifecycle_search_and_backlinks() {
        let dir = std::env::temp_dir().join(format!("vellum_ui_v2_{}", now_ms()));
        let vault = Vault::new(&dir);

        let (st, _, res) = dispatch(
            &vault,
            "POST",
            "/api/page",
            r#"{"title":"Home","markdown":"Hello [[Roadmap]]"}"#,
        );
        assert_eq!(st, "200 OK");
        assert!(res.contains("\"slug\":\"home\""));

        let (st, _, page_json) = dispatch(&vault, "GET", "/api/page?slug=home", "");
        assert_eq!(st, "200 OK");
        assert!(page_json.contains("[[Roadmap]]"));

        let (st, _, t_res) = dispatch(
            &vault,
            "POST",
            "/api/task",
            r#"{"title":"Ship v2.0","priority":"urgent"}"#,
        );
        assert_eq!(st, "200 OK");
        assert!(t_res.contains("VEL-1"));

        let (st, _, _) = dispatch(
            &vault,
            "POST",
            "/api/task/move",
            r#"{"key":"VEL-1","status":"done"}"#,
        );
        assert_eq!(st, "200 OK");

        let (st, _, tasks) = dispatch(&vault, "GET", "/api/tasks", "");
        assert_eq!(st, "200 OK");
        assert!(tasks.contains("100.0"));

        let (st, _, exp) = dispatch(&vault, "GET", "/api/export", "");
        assert_eq!(st, "200 OK");
        assert!(exp.contains("\"exported_pages\":1"));
        assert!(exp.contains("\"exported_tasks\":1"));

        // Verify Origin/CSRF guard blocks cross-origin POST requests.
        assert!(!is_allowed_origin("Origin: https://evil.example\r\n", 8799));
        assert!(is_allowed_origin("Origin: http://127.0.0.1:8799\r\n", 8799));
        assert!(is_allowed_origin("Host: 127.0.0.1:8799\r\n", 8799));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
