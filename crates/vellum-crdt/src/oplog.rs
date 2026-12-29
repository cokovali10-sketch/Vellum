//! Causal Operation Log & Delta-Sync engine for offline-first Vellum replicas.

use crate::VectorClock;
use std::collections::{BTreeMap, HashSet};

/// A single replicated workspace mutation envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpEntry {
    pub op_id: String,
    pub replica_id: String,
    pub seq: u64,
    pub doc_id: String,
    pub payload: String,
}

/// Append-only deduplicated operation log supporting delta sync against a remote [`VectorClock`].
#[derive(Debug, Clone, Default)]
pub struct OpLog {
    pub clock: VectorClock,
    seen: HashSet<String>,
    ops: Vec<OpEntry>,
}

impl OpLog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a new local mutation, advancing the causal [`VectorClock`].
    pub fn append_local(
        &mut self,
        replica_id: &str,
        doc_id: impl Into<String>,
        payload: impl Into<String>,
    ) -> OpEntry {
        let seq = self.clock.tick(replica_id);
        let entry = OpEntry {
            op_id: format!("{}@{}", replica_id, seq),
            replica_id: replica_id.to_string(),
            seq,
            doc_id: doc_id.into(),
            payload: payload.into(),
        };
        self.seen.insert(entry.op_id.clone());
        self.ops.push(entry.clone());
        entry
    }

    /// Compute the minimal delta of operations missing from `remote_clock`.
    pub fn delta_since(&self, remote_clock: &VectorClock) -> Vec<OpEntry> {
        self.ops
            .iter()
            .filter(|op| {
                let known = remote_clock
                    .entries
                    .get(&op.replica_id)
                    .copied()
                    .unwrap_or(0);
                op.seq > known
            })
            .cloned()
            .collect()
    }

    /// Merge incoming remote operations idempotently. Returns number of newly applied ops.
    pub fn merge_delta(&mut self, incoming: &[OpEntry]) -> usize {
        let mut applied = 0usize;
        for op in incoming {
            if self.seen.insert(op.op_id.clone()) {
                let cur = self.clock.entries.entry(op.replica_id.clone()).or_insert(0);
                *cur = (*cur).max(op.seq);
                self.ops.push(op.clone());
                applied += 1;
            }
        }
        applied
    }

    pub fn len(&self) -> usize {
        self.ops.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// Compact summary of operation counts per document.
    pub fn ops_by_doc(&self) -> BTreeMap<String, usize> {
        let mut map = BTreeMap::new();
        for op in &self.ops {
            *map.entry(op.doc_id.clone()).or_insert(0) += 1;
        }
        map
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_sync_transfers_only_missing_ops_idempotently() {
        let mut a = OpLog::new();
        let mut b = OpLog::new();

        let shared = a.append_local("nodeA", "home", "init");
        b.merge_delta(&[shared]);

        a.append_local("nodeA", "home", "edit-2");
        a.append_local("nodeA", "roadmap", "add-phase-3");

        let delta = a.delta_since(&b.clock);
        assert_eq!(delta.len(), 2);
        assert_eq!(b.merge_delta(&delta), 2);
        assert_eq!(b.merge_delta(&delta), 0); // idempotent
        assert_eq!(b.len(), 3);
        assert_eq!(b.ops_by_doc().get("home"), Some(&2));
    }
}
