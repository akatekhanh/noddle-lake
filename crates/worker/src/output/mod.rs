//! Where job results and progress events go: a `ResultSink` (Strategy).
//! Today the only sink is JSON lines on stdout.

mod jsonl;
pub mod value;

pub use jsonl::JsonLines;

use serde_json::Value;

pub trait ResultSink {
    /// One result row of statement `stmt` (0-based), as column -> value.
    fn row(&mut self, stmt: usize, row: serde_json::Map<String, Value>);
    /// A progress event (`attempt`, `retry`, `ready`, `committed`, ...).
    fn event(&mut self, name: &str, detail: Value);
}

/// Collects everything in memory (tests, embedding).
#[derive(Default, Debug)]
pub struct Memory {
    pub rows: Vec<(usize, serde_json::Map<String, Value>)>,
    pub events: Vec<(String, Value)>,
}

impl ResultSink for Memory {
    fn row(&mut self, stmt: usize, row: serde_json::Map<String, Value>) {
        self.rows.push((stmt, row));
    }
    fn event(&mut self, name: &str, detail: Value) {
        self.events.push((name.to_string(), detail));
    }
}
