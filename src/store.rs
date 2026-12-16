//! The most recent requests, kept in memory.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};

/// Keeps the most recent requests' snapshots.
#[derive(Debug)]
pub(crate) struct Store {
    capacity: usize,
    snapshots: Mutex<VecDeque<Value>>,
}

impl Store {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            snapshots: Mutex::default(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<Value>> {
        self.snapshots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps `snapshot`, dropping the oldest one when the store is full.
    pub(crate) fn put(&self, snapshot: Value) {
        let mut snapshots = self.lock();
        snapshots.push_back(snapshot);
        while snapshots.len() > self.capacity {
            snapshots.pop_front();
        }
    }

    pub(crate) fn get(&self, id: &str) -> Option<Value> {
        self.lock().iter().find(|snapshot| snapshot["id"] == id).cloned()
    }

    /// The kept requests' summaries, newest first.
    pub(crate) fn list(&self) -> Vec<Value> {
        self.lock()
            .iter()
            .rev()
            .map(|snapshot| {
                json!({
                    "id": snapshot["id"],
                    "at": snapshot["at"],
                    "method": snapshot["method"],
                    "uri": snapshot["uri"],
                    "status": snapshot["status"],
                    "duration_ms": snapshot["duration_ms"],
                    "ajax": snapshot["ajax"],
                    "inertia": snapshot["inertia_request"],
                    "exceptions": snapshot["exceptions"].as_array().map_or(0, Vec::len),
                })
            })
            .collect()
    }

    pub(crate) fn len(&self) -> usize {
        self.lock().len()
    }

    pub(crate) const fn capacity(&self) -> usize {
        self.capacity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_snapshots_are_dropped() {
        let store = Store::new(2);
        for id in ["a", "b", "c"] {
            store.put(json!({ "id": id, "exceptions": [] }));
        }
        assert!(store.get("a").is_none());
        let ids: Vec<Value> = store.list().into_iter().map(|summary| summary["id"].clone()).collect();
        assert_eq!(ids, [json!("c"), json!("b")]);
    }
}
