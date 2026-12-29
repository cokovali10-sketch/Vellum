//! Bidirectional Markdown parser & serializer with YAML frontmatter, `[[WikiLinks]]`, and `#tags`.

use std::collections::BTreeSet;
use vellum_core::{now_ms, Block, BlockKind, Page, VellumId};

/// Extract all `[[WikiLink]]` targets (supporting `[[Target|Alias]]` syntax).
pub fn extract_wikilinks(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else {
            break;
        };
        let inner = after[..end].trim();
        let target = inner.split('|').next().unwrap_or("").trim();
        if !target.is_empty() {
            out.insert(Page::slugify(target));
        }
        rest = &after[end + 2..];
    }
    out
}

/// Extract inline `#tag` markers (ignoring Markdown headings like `# Title`).
pub fn extract_tags(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for word in text.split_whitespace() {
        if let Some(tag) = word.strip_prefix('#') {
            let clean =
                tag.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '-');
            if !clean.is_empty()
                && !clean.chars().all(|c| c == '#')
                && clean.chars().next().is_some_and(|c| c.is_alphabetic())
            {
                out.insert(clean.to_lowercase());
            }
        }
    }
    out
}

/// Parse a Markdown note with optional YAML frontmatter into a structured [`Page`].
pub fn parse_markdown_page(fallback_title: &str, raw: &str) -> Page {
    let ts = now_ms();
    let mut title = fallback_title.to_string();
    let mut tags = BTreeSet::new();
    let mut links = BTreeSet::new();
    let mut body = raw;

    if let Some(after_open) = raw.strip_prefix("---\n") {
        if let Some(close_idx) = after_open.find("\n---") {
            let fm = &after_open[..close_idx];
            for line in fm.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    let key = k.trim().to_ascii_lowercase();
                    let val = v.trim().trim_matches('"').trim_matches('\'');
                    if key == "title" && !val.is_empty() {
                        title = val.to_string();
                    } else if key == "tags" {
                        let inner = val.trim_start_matches('[').trim_end_matches(']');
                        for t in inner.split(',') {
                            let clean =
                                t.trim().trim_matches('"').trim_matches('\'').to_lowercase();
                            if !clean.is_empty() {
                                tags.insert(clean);
                            }
                        }
                    }
                }
            }
            let rest_start = close_idx + 4;
            body = after_open[rest_start..].trim_start_matches(['\r', '\n']);
        }
    }

    let mut blocks = Vec::new();
    let mut in_code = false;
    let mut code_lang = String::new();
    let mut code_buf = Vec::new();

    for (i, line) in body.lines().enumerate() {
        let trimmed = line.trim_end();
        if let Some(fence_rest) = trimmed.strip_prefix("```") {
            if in_code {
                blocks.push(Block {
                    id: VellumId::from_seed("blk", &format!("{}|code|{}", title, i)),
                    kind: BlockKind::Code {
                        language: std::mem::take(&mut code_lang),
                    },
                    text: code_buf.join("\n"),
                    updated_at_ms: ts,
                });
                code_buf.clear();
                in_code = false;
            } else {
                in_code = true;
                code_lang = fence_rest.trim().to_string();
            }
            continue;
        }
        if in_code {
            code_buf.push(line.to_string());
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }

        links.extend(extract_wikilinks(trimmed));
        tags.extend(extract_tags(trimmed));

        let (kind, text) = if trimmed == "---" || trimmed == "***" {
            (BlockKind::Divider, String::new())
        } else if let Some(rest) = trimmed
            .strip_prefix("- [x] ")
            .or_else(|| trimmed.strip_prefix("- [X] "))
        {
            (BlockKind::Todo { checked: true }, rest.to_string())
        } else if let Some(rest) = trimmed.strip_prefix("- [ ] ") {
            (BlockKind::Todo { checked: false }, rest.to_string())
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            (BlockKind::BulletItem, rest.to_string())
        } else if let Some(rest) = trimmed.strip_prefix("> ") {
            (BlockKind::Quote, rest.to_string())
        } else if trimmed.starts_with('#') {
            let level = trimmed.chars().take_while(|&c| c == '#').count().min(6) as u8;
            let text = trimmed[level as usize..].trim().to_string();
            (BlockKind::Heading(level), text)
        } else {
            (BlockKind::Paragraph, trimmed.to_string())
        };

        blocks.push(Block {
            id: VellumId::from_seed("blk", &format!("{}|{}|{}", title, i, text)),
            kind,
            text,
            updated_at_ms: ts,
        });
    }

    let slug = Page::slugify(&title);
    Page {
        id: VellumId::from_seed("pg", &slug),
        slug,
        title,
        tags,
        blocks,
        links,
        created_at_ms: ts,
        updated_at_ms: ts,
    }
}

/// Serialize a [`Page`] back to clean Markdown with YAML frontmatter.
pub fn serialize_markdown_page(page: &Page) -> String {
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("title: \"{}\"\n", page.title.replace('"', "\\\"")));
    if !page.tags.is_empty() {
        let joined: Vec<&str> = page.tags.iter().map(String::as_str).collect();
        out.push_str(&format!("tags: [{}]\n", joined.join(", ")));
    }
    out.push_str("---\n\n");

    for b in &page.blocks {
        match &b.kind {
            BlockKind::Paragraph => {
                out.push_str(&b.text);
                out.push_str("\n\n");
            }
            BlockKind::Heading(lvl) => {
                out.push_str(&"#".repeat((*lvl).clamp(1, 6) as usize));
                out.push(' ');
                out.push_str(&b.text);
                out.push_str("\n\n");
            }
            BlockKind::BulletItem => {
                out.push_str("- ");
                out.push_str(&b.text);
                out.push('\n');
            }
            BlockKind::Todo { checked } => {
                out.push_str(if *checked { "- [x] " } else { "- [ ] " });
                out.push_str(&b.text);
                out.push('\n');
            }
            BlockKind::Quote => {
                out.push_str("> ");
                out.push_str(&b.text);
                out.push_str("\n\n");
            }
            BlockKind::Code { language } => {
                out.push_str("```");
                out.push_str(language);
                out.push('\n');
                out.push_str(&b.text);
                out.push_str("\n```\n\n");
            }
            BlockKind::Callout { tone } => {
                out.push_str(&format!("> [!{}]\n> {}\n\n", tone.to_uppercase(), b.text));
            }
            BlockKind::Divider => {
                out.push_str("---\n\n");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frontmatter_wikilinks_tags_todos_and_roundtrips() {
        let raw = "---\ntitle: \"Architecture Plan\"\ntags: [rust, core]\n---\n\n# Overview\nSee [[CRDT Engine|CRDT]] and #sync.\n- [x] Build core\n- [ ] Build UI\n";
        let page = parse_markdown_page("fallback", raw);
        assert_eq!(page.title, "Architecture Plan");
        assert!(page.tags.contains("rust") && page.tags.contains("sync"));
        assert!(page.links.contains("crdt-engine"));
        let md = serialize_markdown_page(&page);
        assert!(md.contains("title: \"Architecture Plan\""));
        assert!(md.contains("- [x] Build core"));
    }
}
