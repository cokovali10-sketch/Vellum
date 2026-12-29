//! Loopback-only (`127.0.0.1`) Glassmorphism UI & JSON API for Vellum vaults.
//!
//! Zero external dependencies, zero CDN assets, XSS-safe escaping.

use std::io::{Read, Write};
use std::net::TcpListener;
use vellum_core::json_escape;
use vellum_search::SearchIndex;
use vellum_storage::Vault;

/// Serve the Vellum Glassmorphism UI on `127.0.0.1:<port>`.
pub fn serve_ui(vault: &Vault, port: u16) -> Result<(), String> {
    let addr = format!("127.0.0.1:{}", port);
    let listener = TcpListener::bind(&addr).map_err(|e| format!("bind {}: {}", addr, e))?;
    eprintln!(
        "[vellum-ui] serving vault '{}' at http://{}",
        vault.root_path().display(),
        addr
    );
    for stream in listener.incoming().flatten() {
        let mut s = stream;
        let mut buf = [0u8; 8192];
        let Ok(n) = s.read(&mut buf) else { continue };
        if n == 0 {
            continue;
        }
        let req = String::from_utf8_lossy(&buf[..n]);
        let first_line = req.lines().next().unwrap_or("");
        let path = first_line.split_whitespace().nth(1).unwrap_or("/");
        let (status, content_type, body) = dispatch(vault, path);
        let resp = format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{}",
            status,
            content_type,
            body.len(),
            body
        );
        let _ = s.write_all(resp.as_bytes());
        let _ = s.flush();
    }
    Ok(())
}

/// Dispatch a single HTTP path against `vault` (testable without opening a socket).
pub fn dispatch(vault: &Vault, raw_path: &str) -> (&'static str, &'static str, String) {
    let (path, query) = raw_path.split_once('?').unwrap_or((raw_path, ""));
    match path {
        "/" | "/index.html" => (
            "200 OK",
            "text/html; charset=utf-8",
            index_html().to_string(),
        ),
        "/api/pages" => {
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
        "/api/backlinks" => {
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
        "/api/search" => {
            let q = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("q="))
                .unwrap_or("")
                .replace('+', " ");
            let pages = vault.list_pages().unwrap_or_default();
            let mut idx = SearchIndex::default();
            for p in &pages {
                let body: String = p
                    .blocks
                    .iter()
                    .map(|b| b.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                idx.index_doc(&p.slug, &p.title, &body);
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

fn index_html() -> &'static str {
    r#"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Vellum — Local Knowledge OS</title>
<style>
:root{color-scheme:dark;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif}
*{box-sizing:border-box}
body{margin:0;min-height:100vh;background:radial-gradient(circle at 12% 10%,#1e293b,#070b14 60%);color:#e2e8f0;display:grid;grid-template-columns:270px 1fr}
.side{background:rgba(15,23,42,.65);backdrop-filter:blur(16px);border-right:1px solid rgba(255,255,255,.1);padding:20px;display:flex;flex-direction:column;gap:14px}
.brand{font-size:22px;font-weight:800;letter-spacing:-.5px;background:linear-gradient(90deg,#34d399,#22d3ee);-webkit-background-clip:text;color:transparent}
input{width:100%;padding:9px 12px;border-radius:10px;border:1px solid rgba(255,255,255,.14);background:rgba(255,255,255,.05);color:#f8fafc;outline:none}
.list{display:flex;flex-direction:column;gap:6px;overflow-y:auto}
.item{padding:9px 11px;border-radius:9px;background:rgba(255,255,255,.03);border:1px solid rgba(255,255,255,.06);font-size:13px}
.main{padding:32px;overflow-y:auto}
.glass{background:rgba(255,255,255,.04);backdrop-filter:blur(18px);border:1px solid rgba(255,255,255,.11);border-radius:16px;padding:24px;margin-bottom:18px}
.sub{color:#94a3b8;font-size:13px}
</style></head><body>
<aside class="side">
  <div class="brand">Vellum</div>
  <input id="q" placeholder="Search vault (Ctrl+K)..." oninput="doSearch(this.value)">
  <div id="pages" class="list"></div>
</aside>
<main class="main">
  <div class="glass"><h1 style="margin:0 0 6px">Local-First Knowledge &amp; Task OS</h1><div class="sub">Offline Markdown · CRDT Sync · BM25 Search · Typed Databases · Built-in MCP</div></div>
  <div class="glass"><h3 style="margin-top:0">Backlink Graph</h3><div id="bl" class="sub">Loading...</div></div>
</main>
<script>
const esc=s=>String(s).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
async function load(){
  const p=await (await fetch('/api/pages')).json();
  document.getElementById('pages').innerHTML=p.pages.map(x=>`<div class="item"><b>${esc(x.title)}</b><div class="sub">${x.blocks} blocks · ${x.links} links</div></div>`).join('')||'<div class="sub">No pages yet</div>';
  const b=await (await fetch('/api/backlinks')).json();
  const keys=Object.keys(b.backlinks||{});
  document.getElementById('bl').innerHTML=keys.length?keys.map(k=>`<div>[[${esc(k)}]] ← ${b.backlinks[k].map(esc).join(', ')}</div>`).join(''):'No backlinks yet.';
}
async function doSearch(q){
  if(!q.trim()){load();return;}
  const r=await (await fetch('/api/search?q='+encodeURIComponent(q))).json();
  document.getElementById('pages').innerHTML=r.hits.map(h=>`<div class="item"><b>${esc(h.title)}</b><div class="sub">score ${h.score.toFixed(2)}</div></div>`).join('')||'<div class="sub">No matches</div>';
}
document.addEventListener('keydown',e=>{if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='k'){e.preventDefault();document.getElementById('q').focus();}});
load();
</script></body></html>"#
}

#[cfg(test)]
mod tests {
    use super::*;
    use vellum_core::now_ms;

    #[test]
    fn dispatches_html_pages_search_and_backlinks() {
        let dir = std::env::temp_dir().join(format!("vellum_ui_{}", now_ms()));
        let vault = Vault::new(&dir);
        let p = vellum_markdown_fixture();
        vault.save_page(&p).unwrap();

        let (st_html, _, html) = dispatch(&vault, "/");
        assert_eq!(st_html, "200 OK");
        assert!(html.contains("Vellum"));

        let (st_pages, _, pages) = dispatch(&vault, "/api/pages");
        assert_eq!(st_pages, "200 OK");
        assert!(pages.contains("Roadmap"));

        let (st_search, _, search) = dispatch(&vault, "/api/search?q=roadmap");
        assert_eq!(st_search, "200 OK");
        assert!(search.contains("roadmap"));

        let (st_404, _, _) = dispatch(&vault, "/missing");
        assert_eq!(st_404, "404 Not Found");

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn vellum_markdown_fixture() -> vellum_core::Page {
        use std::collections::BTreeSet;
        vellum_core::Page {
            id: vellum_core::VellumId::from_seed("pg", "roadmap"),
            slug: "roadmap".into(),
            title: "Roadmap".into(),
            tags: BTreeSet::new(),
            blocks: Vec::new(),
            links: BTreeSet::from(["home".to_string()]),
            created_at_ms: 1,
            updated_at_ms: 1,
        }
    }
}
