//! Fast, offline, zero-dependency BM25 full-text inverted index.

use std::collections::{BTreeMap, HashMap};

/// Ranked search hit returned by [`SearchIndex::search`].
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub doc_id: String,
    pub title: String,
    pub score: f64,
}

#[derive(Debug, Clone)]
struct DocMeta {
    title: String,
    len: usize,
}

/// Incremental in-memory BM25 search index.
#[derive(Debug, Clone, Default)]
pub struct SearchIndex {
    docs: BTreeMap<String, DocMeta>,
    /// term -> (doc_id -> term_freq)
    postings: HashMap<String, HashMap<String, usize>>,
    total_terms: usize,
}

impl SearchIndex {
    /// Insert or replace a document in the index.
    pub fn index_doc(&mut self, doc_id: impl Into<String>, title: impl Into<String>, body: &str) {
        let id = doc_id.into();
        self.remove_doc(&id);
        let title_str = title.into();
        let combined = format!("{} {} {}", title_str, title_str, body);
        let tokens = tokenize(&combined);
        let len = tokens.len();
        self.total_terms += len;
        self.docs.insert(
            id.clone(),
            DocMeta {
                title: title_str,
                len,
            },
        );
        for tok in tokens {
            *self
                .postings
                .entry(tok)
                .or_default()
                .entry(id.clone())
                .or_insert(0) += 1;
        }
    }

    /// Remove a document cleanly from postings and statistics.
    pub fn remove_doc(&mut self, doc_id: &str) {
        if let Some(meta) = self.docs.remove(doc_id) {
            self.total_terms = self.total_terms.saturating_sub(meta.len);
            self.postings.retain(|_, docs| {
                docs.remove(doc_id);
                !docs.is_empty()
            });
        }
    }

    /// Query documents ranked by BM25 (`k1=1.5`, `b=0.75`).
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        let n = self.docs.len() as f64;
        if n == 0.0 {
            return Vec::new();
        }
        let avg_dl = (self.total_terms as f64 / n).max(1.0);
        let k1 = 1.5;
        let b = 0.75;
        let mut scores: HashMap<&str, f64> = HashMap::new();

        for term in tokenize(query) {
            let Some(post) = self.postings.get(&term) else {
                continue;
            };
            let df = post.len() as f64;
            let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
            for (doc_id, &tf) in post {
                let dl = self.docs.get(doc_id).map(|m| m.len).unwrap_or(1) as f64;
                let tf_f = tf as f64;
                let denom = tf_f + k1 * (1.0 - b + b * (dl / avg_dl));
                *scores.entry(doc_id.as_str()).or_insert(0.0) += idf * (tf_f * (k1 + 1.0)) / denom;
            }
        }

        let mut hits: Vec<SearchHit> = scores
            .into_iter()
            .filter_map(|(id, score)| {
                let meta = self.docs.get(id)?;
                Some(SearchHit {
                    doc_id: id.to_string(),
                    title: meta.title.clone(),
                    score,
                })
            })
            .collect();
        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.doc_id.cmp(&b.doc_id))
        });
        hits.truncate(limit.clamp(1, 100));
        hits
    }
}

/// Lowercase Unicode alphanumeric tokenizer.
pub fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bm25_ranks_exact_title_match_first_and_removes_deleted_docs() {
        let mut idx = SearchIndex::default();
        idx.index_doc("p1", "CRDT Sync Engine", "offline merge lamport clock");
        idx.index_doc("p2", "Grocery List", "milk bread apples");
        let hits = idx.search("crdt sync", 5);
        assert_eq!(hits[0].doc_id, "p1");
        idx.remove_doc("p1");
        assert!(idx.search("crdt", 5).is_empty());
    }
}
