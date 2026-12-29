//! Durable, atomic, local-first Markdown vault storage.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use vellum_core::{Page, VellumError, VellumResult};
use vellum_markdown::{parse_markdown_page, serialize_markdown_page};

/// Local-first vault layout:
/// `<root>/pages/*.md` and `<root>/.vellum/`.
#[derive(Debug, Clone)]
pub struct Vault {
    pub root: PathBuf,
}

impl Vault {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn pages_dir(&self) -> PathBuf {
        self.root.join("pages")
    }

    pub fn meta_dir(&self) -> PathBuf {
        self.root.join(".vellum")
    }

    /// Initialize vault directory structure idempotently.
    pub fn init(&self) -> VellumResult<()> {
        fs::create_dir_all(self.pages_dir()).map_err(|e| VellumError::Io(e.to_string()))?;
        fs::create_dir_all(self.meta_dir()).map_err(|e| VellumError::Io(e.to_string()))?;
        Ok(())
    }

    /// Save a [`Page`] atomically as Markdown (`<slug>.md`).
    pub fn save_page(&self, page: &Page) -> VellumResult<PathBuf> {
        self.init()?;
        let target = self.pages_dir().join(format!("{}.md", page.slug));
        let tmp = self
            .meta_dir()
            .join(format!("{}.{}.tmp", page.slug, std::process::id()));
        let md = serialize_markdown_page(page);
        {
            let mut f = File::create(&tmp).map_err(|e| VellumError::Io(e.to_string()))?;
            f.write_all(md.as_bytes())
                .map_err(|e| VellumError::Io(e.to_string()))?;
            f.sync_all().map_err(|e| VellumError::Io(e.to_string()))?;
        }
        if target.exists() {
            let _ = fs::remove_file(&target);
        }
        fs::rename(&tmp, &target).map_err(|e| VellumError::Io(e.to_string()))?;
        Ok(target)
    }

    /// Validate a page slug strictly to prevent path traversal (`..`, `/`, `\`, `:`).
    pub fn validate_slug(slug: &str) -> VellumResult<()> {
        if slug.is_empty()
            || slug.contains("..")
            || slug.contains('/')
            || slug.contains('\\')
            || slug.contains(':')
            || slug.chars().any(|c| c.is_control())
        {
            return Err(VellumError::InvalidInput(format!(
                "invalid page slug '{}'",
                slug
            )));
        }
        Ok(())
    }

    /// Load a single page by slug (strictly confined to `pages/`).
    pub fn load_page(&self, slug: &str) -> VellumResult<Page> {
        Self::validate_slug(slug)?;
        let path = self.pages_dir().join(format!("{}.md", slug));
        if !path.exists() {
            return Err(VellumError::NotFound(format!("page '{}'", slug)));
        }
        if let (Ok(canon_dir), Ok(canon_file)) =
            (fs::canonicalize(self.pages_dir()), fs::canonicalize(&path))
        {
            if !canon_file.starts_with(&canon_dir) {
                return Err(VellumError::InvalidInput(format!(
                    "path escapes vault: '{}'",
                    slug
                )));
            }
        }
        let raw = fs::read_to_string(&path).map_err(|e| VellumError::Io(e.to_string()))?;
        Ok(parse_markdown_page(slug, &raw))
    }

    /// Load all Markdown pages in the vault sorted by slug.
    pub fn list_pages(&self) -> VellumResult<Vec<Page>> {
        let dir = self.pages_dir();
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut pages = Vec::new();
        for entry in fs::read_dir(dir).map_err(|e| VellumError::Io(e.to_string()))? {
            let Ok(entry) = entry else { continue };
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            let slug = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("untitled")
                .to_string();
            if let Ok(raw) = fs::read_to_string(&p) {
                pages.push(parse_markdown_page(&slug, &raw));
            }
        }
        pages.sort_by(|a, b| a.slug.cmp(&b.slug));
        Ok(pages)
    }

    /// Return backlinks: `target_slug -> [source_slugs]`.
    pub fn backlinks(&self) -> VellumResult<std::collections::BTreeMap<String, Vec<String>>> {
        let mut map: std::collections::BTreeMap<String, Vec<String>> =
            std::collections::BTreeMap::new();
        for page in self.list_pages()? {
            for link in page.links {
                map.entry(link).or_default().push(page.slug.clone());
            }
        }
        Ok(map)
    }

    pub fn root_path(&self) -> &Path {
        &self.root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vellum_core::now_ms;

    #[test]
    fn saves_loads_and_computes_backlinks_atomically() {
        let dir = std::env::temp_dir().join(format!("vellum_vault_{}", now_ms()));
        let vault = Vault::new(&dir);
        let p1 = parse_markdown_page("Home", "# Home\nCheck [[Roadmap]] #start\n");
        let p2 = parse_markdown_page("Roadmap", "# Roadmap\nShip v1.\n");
        vault.save_page(&p1).unwrap();
        vault.save_page(&p2).unwrap();

        let loaded = vault.load_page("home").unwrap();
        assert_eq!(loaded.title, "Home");
        assert_eq!(vault.list_pages().unwrap().len(), 2);

        let bl = vault.backlinks().unwrap();
        assert_eq!(bl.get("roadmap"), Some(&vec!["home".to_string()]));
        assert!(vault.load_page("../../secret").is_err());
        assert!(vault.load_page("sub/page").is_err());
        assert!(vault.load_page("C:evil").is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
