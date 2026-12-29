//! Conflict-free replicated data types (CRDTs) for Vellum offline-first collaboration.
//!
//! Guarantees strong eventual consistency (commutativity, associativity, idempotency)
//! across devices syncing offline without a central coordinator.

pub mod oplog;
pub mod rga;

use std::collections::{BTreeMap, BTreeSet};

/// Logical Lamport timestamp paired with deterministic `replica_id` tie-breaking.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LamportStamp {
    pub counter: u64,
    pub replica_id: String,
}

impl LamportStamp {
    pub fn new(counter: u64, replica_id: impl Into<String>) -> Self {
        Self {
            counter,
            replica_id: replica_id.into(),
        }
    }

    pub fn tick(&mut self) -> Self {
        self.counter = self.counter.saturating_add(1);
        self.clone()
    }

    pub fn observe(&mut self, remote: &Self) {
        self.counter = self.counter.max(remote.counter).saturating_add(1);
    }
}

/// Vector clock tracking causal history across replicas.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VectorClock {
    pub entries: BTreeMap<String, u64>,
}

impl VectorClock {
    pub fn tick(&mut self, replica_id: &str) -> u64 {
        let next = self.entries.get(replica_id).copied().unwrap_or(0) + 1;
        self.entries.insert(replica_id.to_string(), next);
        next
    }

    pub fn merge(&mut self, other: &Self) {
        for (k, &v) in &other.entries {
            let cur = self.entries.entry(k.clone()).or_insert(0);
            *cur = (*cur).max(v);
        }
    }

    /// Returns `true` when `self` happened strictly before `other`.
    pub fn happens_before(&self, other: &Self) -> bool {
        let mut strictly_less = false;
        let keys: BTreeSet<&String> = self.entries.keys().chain(other.entries.keys()).collect();
        for k in keys {
            let a = self.entries.get(k).copied().unwrap_or(0);
            let b = other.entries.get(k).copied().unwrap_or(0);
            if a > b {
                return false;
            }
            if a < b {
                strictly_less = true;
            }
        }
        strictly_less
    }

    pub fn is_concurrent(&self, other: &Self) -> bool {
        !self.happens_before(other) && !other.happens_before(self) && self != other
    }
}

/// Last-Write-Wins Register keyed by [`LamportStamp`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LwwRegister<T> {
    pub value: T,
    pub stamp: LamportStamp,
}

impl<T: Clone> LwwRegister<T> {
    pub fn new(value: T, stamp: LamportStamp) -> Self {
        Self { value, stamp }
    }

    /// Merge another register state. Returns `true` if `self` updated.
    pub fn merge(&mut self, other: &Self) -> bool {
        if other.stamp > self.stamp {
            self.value = other.value.clone();
            self.stamp = other.stamp.clone();
            true
        } else {
            false
        }
    }
}

/// Last-Write-Wins Element Set supporting concurrent adds and tombstoned removes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LwwSet {
    pub adds: BTreeMap<String, LamportStamp>,
    pub removes: BTreeMap<String, LamportStamp>,
}

impl LwwSet {
    pub fn add(&mut self, item: impl Into<String>, stamp: LamportStamp) {
        let key = item.into();
        let replace = self.adds.get(&key).is_none_or(|cur| stamp > *cur);
        if replace {
            self.adds.insert(key, stamp);
        }
    }

    pub fn remove(&mut self, item: impl Into<String>, stamp: LamportStamp) {
        let key = item.into();
        let replace = self.removes.get(&key).is_none_or(|cur| stamp > *cur);
        if replace {
            self.removes.insert(key, stamp);
        }
    }

    pub fn contains(&self, item: &str) -> bool {
        match (self.adds.get(item), self.removes.get(item)) {
            (Some(a), Some(r)) => a > r,
            (Some(_), None) => true,
            _ => false,
        }
    }

    pub fn active_items(&self) -> Vec<String> {
        self.adds
            .keys()
            .filter(|k| self.contains(k))
            .cloned()
            .collect()
    }

    /// Commutative, associative, idempotent merge with another replica.
    pub fn merge(&mut self, other: &Self) {
        for (k, st) in &other.adds {
            self.add(k.clone(), st.clone());
        }
        for (k, st) in &other.removes {
            self.remove(k.clone(), st.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lww_register_and_set_converge_regardless_of_merge_order() {
        let mut r1 = LwwRegister::new("draft-a", LamportStamp::new(2, "alice"));
        let r2 = LwwRegister::new("draft-b", LamportStamp::new(2, "bob"));
        r1.merge(&r2);
        assert_eq!(r1.value, "draft-b"); // deterministic tie-break: "bob" > "alice"

        let mut s_a = LwwSet::default();
        s_a.add("task-1", LamportStamp::new(1, "a"));
        s_a.remove("task-1", LamportStamp::new(2, "a"));

        let mut s_b = LwwSet::default();
        s_b.add("task-1", LamportStamp::new(3, "b")); // re-add wins

        let mut ab = s_a.clone();
        ab.merge(&s_b);
        let mut ba = s_b.clone();
        ba.merge(&s_a);
        assert_eq!(ab.active_items(), ba.active_items());
        assert!(ab.contains("task-1"));
    }

    #[test]
    fn vector_clock_detects_causality_and_concurrency() {
        let mut a = VectorClock::default();
        a.tick("nodeA");
        let mut b = a.clone();
        b.tick("nodeB");
        assert!(a.happens_before(&b));

        a.tick("nodeA");
        assert!(a.is_concurrent(&b));
    }
}
