//! JSON-lines sink: `{"stmt":0,"row":{...}}` per row and
//! `{"event":"name",...detail}` per event, one object per line.

use super::ResultSink;
use serde_json::{Map, Value, json};
use std::io::Write;

pub struct JsonLines<W: Write> {
    out: W,
}

impl<W: Write> JsonLines<W> {
    pub fn new(out: W) -> Self {
        Self { out }
    }

    pub fn into_inner(self) -> W {
        self.out
    }

    fn line(&mut self, v: Value) {
        // A closed stdout must not turn a committed job into a failure.
        let _ = writeln!(self.out, "{v}");
        let _ = self.out.flush();
    }
}

impl<W: Write> ResultSink for JsonLines<W> {
    fn row(&mut self, stmt: usize, row: Map<String, Value>) {
        self.line(json!({ "stmt": stmt, "row": row }));
    }

    fn event(&mut self, name: &str, detail: Value) {
        let mut obj = match detail {
            Value::Object(m) => m,
            Value::Null => Map::new(),
            other => Map::from_iter([("detail".to_string(), other)]),
        };
        obj.insert("event".into(), Value::String(name.into()));
        self.line(Value::Object(obj));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_one_object_per_line() {
        let mut sink = JsonLines::new(Vec::new());
        sink.row(1, Map::from_iter([("n".to_string(), json!(3))]));
        sink.event("retry", json!({ "attempt": 1 }));
        sink.event("ready", Value::Null);
        let text = String::from_utf8(sink.into_inner()).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines[0], json!({ "stmt": 1, "row": { "n": 3 } }));
        assert_eq!(lines[1], json!({ "event": "retry", "attempt": 1 }));
        assert_eq!(lines[2], json!({ "event": "ready" }));
    }
}
