//! Replicated Growable Array (RGA) sequence CRDT for conflict-free collaborative text editing.
//!
//! Concurrent insertions at the same position are deterministically ordered by
//! descending [`LamportStamp`], guaranteeing strong eventual consistency across replicas.

use crate::LamportStamp;

/// Single character node in the RGA linked sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgaNode {
    pub id: LamportStamp,
    pub origin: Option<LamportStamp>,
    pub ch: char,
    pub deleted: bool,
}

/// Collaborative text operation replicated between peers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RgaOp {
    Insert {
        id: LamportStamp,
        origin: Option<LamportStamp>,
        ch: char,
    },
    Delete {
        target: LamportStamp,
    },
}

/// Conflict-free collaborative text buffer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RgaText {
    nodes: Vec<RgaNode>,
}

impl RgaText {
    pub fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    /// Insert a character after `origin` (or at head when `origin` is `None`).
    pub fn insert(&mut self, origin: Option<LamportStamp>, ch: char, id: LamportStamp) -> RgaOp {
        let op = RgaOp::Insert {
            id: id.clone(),
            origin: origin.clone(),
            ch,
        };
        self.apply(op.clone());
        op
    }

    /// Tombstone-delete the character identified by `target`.
    pub fn delete(&mut self, target: LamportStamp) -> RgaOp {
        let op = RgaOp::Delete {
            target: target.clone(),
        };
        self.apply(op.clone());
        op
    }

    /// Apply any remote or local [`RgaOp`] idempotently.
    pub fn apply(&mut self, op: RgaOp) {
        match op {
            RgaOp::Insert { id, origin, ch } => {
                // Idempotent: ignore duplicate operation IDs.
                if self.nodes.iter().any(|n| n.id == id) {
                    return;
                }
                let mut pos = match &origin {
                    None => 0,
                    Some(orig_id) => self
                        .nodes
                        .iter()
                        .position(|n| n.id == *orig_id)
                        .map(|i| i + 1)
                        .unwrap_or(self.nodes.len()),
                };
                // Skip past any concurrent siblings with strictly higher LamportStamp.
                while pos < self.nodes.len() && self.nodes[pos].id > id {
                    pos += 1;
                }
                self.nodes.insert(
                    pos,
                    RgaNode {
                        id,
                        origin,
                        ch,
                        deleted: false,
                    },
                );
            }
            RgaOp::Delete { target } => {
                if let Some(n) = self.nodes.iter_mut().find(|n| n.id == target) {
                    n.deleted = true;
                }
            }
        }
    }

    /// Materialize visible (non-tombstoned) text.
    pub fn render(&self) -> String {
        self.nodes
            .iter()
            .filter(|n| !n.deleted)
            .map(|n| n.ch)
            .collect()
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_inserts_and_deletes_converge_identically() {
        let mut a = RgaText::new();
        let mut b = RgaText::new();

        let id_h = LamportStamp::new(1, "A");
        let op_h = a.insert(None, 'H', id_h.clone());
        b.apply(op_h);

        // Concurrent edits after 'H'
        let op_i = a.insert(Some(id_h.clone()), 'i', LamportStamp::new(2, "A"));
        let op_o = b.insert(Some(id_h.clone()), 'o', LamportStamp::new(2, "B"));

        // Exchange ops out of order
        a.apply(op_o);
        b.apply(op_i);
        assert_eq!(a.render(), b.render());
        assert_eq!(a.render(), "Hoi"); // 'B' > 'A' deterministic tie-break

        // Idempotent duplicate apply
        let del = a.delete(id_h.clone());
        a.apply(del.clone());
        b.apply(del);
        assert_eq!(a.render(), b.render());
        assert_eq!(a.render(), "oi");
    }
}
