//! Built-in zero-dependency stdio JSON-RPC 2.0 MCP server for Vellum vaults.
//!
//! Uses `vellum_core::json::parse_json` (strict RFC 8259) and exposes 4 local-first
//! tools (`vellum_search`, `vellum_read`, `vellum_write`, `vellum_backlinks`).

use std::io::{BufRead, Write};
use vellum_core::json::{parse_json, JsonValue};
use vellum_core::json_escape;
use vellum_markdown::{parse_markdown_page, serialize_markdown_page};
use vellum_search::SearchIndex;
use vellum_storage::Vault;

const TOOLS_JSON: &str = r#"{"tools":[{"name":"vellum_search","description":"BM25 search across Vellum vault pages.","inputSchema":{"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}},{"name":"vellum_read","description":"Read a Vellum page as Markdown by slug.","inputSchema":{"type":"object","properties":{"slug":{"type":"string"}},"required":["slug"]}},{"name":"vellum_write","description":"Create or update a Vellum Markdown page atomically.","inputSchema":{"type":"object","properties":{"title":{"type":"string"},"body":{"type":"string"}},"required":["title","body"]}},{"name":"vellum_backlinks","description":"List [[WikiLink]] backlinks in the vault.","inputSchema":{"type":"object","properties":{}}}]}"#;

/// Run the blocking stdio MCP event loop against `vault`.
pub fn serve_stdio(vault: &Vault) {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let Ok(raw) = line else { break };
        if raw.trim().is_empty() {
            continue;
        }
        if let Some(resp) = handle_line(vault, &raw) {
            let _ = writeln!(out, "{}", resp);
            let _ = out.flush();
        }
    }
}

/// Handle a single JSON-RPC 2.0 line against `vault`.
pub fn handle_line(vault: &Vault, line: &str) -> Option<String> {
    let req = match parse_json(line) {
        Ok(v) => v,
        Err(e) => {
            return Some(format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{{\"code\":-32700,\"message\":\"Parse error: {}\"}}}}",
                json_escape(&e)
            ));
        }
    };
    let id_json = req.get("id").map(JsonValue::to_json)?;
    let method = req.get("method").and_then(JsonValue::as_str).unwrap_or("");

    match method {
        "initialize" => Some(format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{{\"protocolVersion\":\"2024-11-05\",\"capabilities\":{{\"tools\":{{}}}},\"serverInfo\":{{\"name\":\"vellum\",\"version\":\"{}\"}}}}}}",
            id_json,
            env!("CARGO_PKG_VERSION")
        )),
        "ping" => Some(format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{{}}}}",
            id_json
        )),
        "tools/list" => Some(format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{}}}",
            id_json, TOOLS_JSON
        )),
        "tools/call" => Some(handle_tool_call(vault, &id_json, req.get("params"))),
        _ => Some(format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{},\"error\":{{\"code\":-32601,\"message\":\"Method not found: {}\"}}}}",
            id_json,
            json_escape(method)
        )),
    }
}

fn handle_tool_call(vault: &Vault, id_json: &str, params: Option<&JsonValue>) -> String {
    let name = params
        .and_then(|p| p.get("name"))
        .and_then(JsonValue::as_str)
        .unwrap_or("");
    let args = params.and_then(|p| p.get("arguments"));

    match name {
        "vellum_search" => {
            let query = args
                .and_then(|a| a.get("query"))
                .and_then(JsonValue::as_str)
                .unwrap_or("");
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
                .search(query, 15)
                .into_iter()
                .map(|h| format!("[{:.3}] {} ({})", h.score, h.title, h.doc_id))
                .collect();
            let text = if hits.is_empty() {
                format!("No matches for '{}'", query)
            } else {
                hits.join("\n")
            };
            ok_text(id_json, &text)
        }
        "vellum_read" => {
            let slug = args
                .and_then(|a| a.get("slug"))
                .and_then(JsonValue::as_str)
                .unwrap_or("");
            match vault.load_page(slug) {
                Ok(page) => ok_text(id_json, &serialize_markdown_page(&page)),
                Err(e) => err_text(id_json, &e.to_string()),
            }
        }
        "vellum_write" => {
            let title = args
                .and_then(|a| a.get("title"))
                .and_then(JsonValue::as_str)
                .unwrap_or("");
            let body = args
                .and_then(|a| a.get("body"))
                .and_then(JsonValue::as_str)
                .unwrap_or("");
            if title.trim().is_empty() {
                return err_text(id_json, "title must not be empty");
            }
            let page = parse_markdown_page(title, body);
            match vault.save_page(&page) {
                Ok(_) => ok_text(
                    id_json,
                    &format!("Saved page '{}' ({})", page.title, page.slug),
                ),
                Err(e) => err_text(id_json, &e.to_string()),
            }
        }
        "vellum_backlinks" => match vault.backlinks() {
            Ok(map) => {
                let lines: Vec<String> = map
                    .into_iter()
                    .map(|(t, srcs)| format!("[[{}]] <- {}", t, srcs.join(", ")))
                    .collect();
                let text = if lines.is_empty() {
                    "No backlinks found.".to_string()
                } else {
                    lines.join("\n")
                };
                ok_text(id_json, &text)
            }
            Err(e) => err_text(id_json, &e.to_string()),
        },
        _ => err_text(id_json, &format!("Unknown tool '{}'", name)),
    }
}

fn ok_text(id_json: &str, text: &str) -> String {
    format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{{\"content\":[{{\"type\":\"text\",\"text\":\"{}\"}}],\"isError\":false}}}}",
        id_json,
        json_escape(text)
    )
}

fn err_text(id_json: &str, text: &str) -> String {
    format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{{\"content\":[{{\"type\":\"text\",\"text\":\"{}\"}}],\"isError\":true}}}}",
        id_json,
        json_escape(text)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use vellum_core::now_ms;

    #[test]
    fn mcp_lists_tools_writes_searches_reads_and_rejects_bad_json() {
        let dir = std::env::temp_dir().join(format!("vellum_mcp_{}", now_ms()));
        let vault = Vault::new(&dir);

        let bad = handle_line(&vault, "{not-json").unwrap();
        assert!(bad.contains("-32700"));

        let list =
            handle_line(&vault, r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).unwrap();
        assert!(list.contains("vellum_search") && list.contains("vellum_write"));

        let write = handle_line(
            &vault,
            r#"{"jsonrpc":"2.0","id":"w1","method":"tools/call","params":{"name":"vellum_write","arguments":{"title":"Spec","body":"See [[Roadmap]]"}}}"#,
        )
        .unwrap();
        assert!(write.contains("Saved page"));

        let search = handle_line(
            &vault,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"vellum_search","arguments":{"query":"roadmap"}}}"#,
        )
        .unwrap();
        assert!(search.contains("Spec"));

        let read = handle_line(
            &vault,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"vellum_read","arguments":{"slug":"spec"}}}"#,
        )
        .unwrap();
        assert!(read.contains("See [[Roadmap]]"));

        // Path traversal rejected safely by Vault::load_page
        let trav = handle_line(
            &vault,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"vellum_read","arguments":{"slug":"../../evil"}}}"#,
        )
        .unwrap();
        assert!(trav.contains("\"isError\":true"));

        assert!(handle_line(
            &vault,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
        )
        .is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
