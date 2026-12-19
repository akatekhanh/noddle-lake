//! Reading the endpoint's answer: the text pieces of an OpenAI-compatible
//! SSE stream as they come (`Deltas`), and once it ends the SQL block and
//! the explanation around it (`parse`).

use serde_json::Value;

use super::Mode;

/// The final reading of an answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    pub sql: Option<String>,
    pub explanation: Option<String>,
}

fn fence_end(text: &str) -> Option<(usize, usize)> {
    let start = text.find("```")?;
    let after_ticks = start + 3;
    let body_start = text[after_ticks..]
        .find('\n')
        .map_or(text.len(), |n| after_ticks + n + 1);
    let lang = text[after_ticks..body_start].trim().to_ascii_lowercase();
    if !lang.is_empty() && lang != "sql" && !lang.starts_with("sql ") {
        return None;
    }
    Some((start, body_start))
}

/// The answer's first SQL (or unlabelled) fenced block, and the text
/// around it. Complete mode answers bare text: all of it is the SQL.
pub fn parse(mode: Mode, text: &str) -> Answer {
    let trimmed = text.trim();
    if mode == Mode::Complete {
        let bare = trimmed
            .trim_start_matches("```sql")
            .trim_start_matches("```")
            .trim_end_matches("```");
        let sql = bare.trim_matches('\n').trim_end();
        return Answer {
            sql: (!sql.trim().is_empty()).then(|| sql.to_string()),
            explanation: None,
        };
    }
    let Some((start, body)) = fence_end(trimmed) else {
        return Answer {
            sql: None,
            explanation: (!trimmed.is_empty()).then(|| trimmed.to_string()),
        };
    };
    let rest = &trimmed[body..];
    let (code, after) = match rest.find("```") {
        Some(end) => (&rest[..end], &rest[end + 3..]),
        None => (rest, ""),
    };
    let sql = code.trim();
    let explanation = format!("{}\n\n{}", trimmed[..start].trim(), after.trim());
    let explanation = explanation.trim();
    Answer {
        sql: (!sql.is_empty()).then(|| sql.to_string()),
        explanation: (!explanation.is_empty()).then(|| explanation.to_string()),
    }
}

/// What one SSE line of the provider's stream says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    /// The provider reported an error inside the stream.
    Failed,
}

/// The text pieces of an OpenAI-compatible SSE stream, from bytes that
/// may split lines (and UTF-8 characters) anywhere.
#[derive(Default)]
pub struct Deltas {
    line: Vec<u8>,
}

fn piece(line: &[u8]) -> Option<Piece> {
    let text = std::str::from_utf8(line).ok()?;
    let data = text.trim().strip_prefix("data:")?.trim();
    if data == "[DONE]" {
        return None;
    }
    let v: Value = serde_json::from_str(data).ok()?;
    if v.get("error").is_some_and(|e| !e.is_null()) {
        return Some(Piece::Failed);
    }
    let choice = v.get("choices")?.get(0)?;
    let content = choice
        .pointer("/delta/content")
        .or_else(|| choice.pointer("/message/content"))
        .or_else(|| choice.get("text"))?
        .as_str()?;
    (!content.is_empty()).then(|| Piece::Text(content.to_string()))
}

impl Deltas {
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<Piece> {
        let mut out = Vec::new();
        for b in chunk {
            if *b == b'\n' {
                let line = std::mem::take(&mut self.line);
                out.extend(piece(&line));
            } else {
                self.line.push(*b);
            }
        }
        out
    }

    /// The last line, when the stream did not end with a newline.
    pub fn finish(&mut self) -> Option<Piece> {
        let line = std::mem::take(&mut self.line);
        piece(&line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_sql_from_the_explanation() {
        let a = parse(
            Mode::Generate,
            "Here you go:\n```sql\nSELECT 1;\n```\nIt selects one.",
        );
        assert_eq!(a.sql.as_deref(), Some("SELECT 1;"));
        assert_eq!(
            a.explanation.as_deref(),
            Some("Here you go:\n\nIt selects one.")
        );
        let plain = parse(Mode::Explain, "It counts rows.");
        assert_eq!(plain.sql, None);
        assert_eq!(plain.explanation.as_deref(), Some("It counts rows."));
        let python = parse(Mode::Chat, "```python\nprint(1)\n```");
        assert_eq!(python.sql, None);
        let open = parse(Mode::Fix, "```\nselect 2");
        assert_eq!(open.sql.as_deref(), Some("select 2"));
    }

    #[test]
    fn a_completion_is_the_bare_text() {
        let a = parse(Mode::Complete, "```sql\n* FROM t\n```");
        assert_eq!(a.sql.as_deref(), Some("* FROM t"));
        assert_eq!(parse(Mode::Complete, "  ").sql, None);
    }

    #[test]
    fn reads_text_pieces_from_split_sse_lines() {
        let mut d = Deltas::default();
        let euro = "€".as_bytes();
        let mut first = b"data: {\"choices\":[{\"delta\":{\"content\":\"5 ".to_vec();
        first.extend_from_slice(&euro[..1]);
        assert!(d.feed(&first).is_empty());
        let mut second = euro[1..].to_vec();
        second.extend_from_slice(b"\"}}]}\n\ndata: {\"choices\":[],\"usage\":{}}\n\n");
        assert_eq!(d.feed(&second), [Piece::Text("5 €".into())]);
        assert_eq!(
            d.feed(b"data: {\"error\":{\"message\":\"x\"}}\n"),
            [Piece::Failed]
        );
        d.feed(b"data: [DONE]");
        assert_eq!(d.finish(), None);
    }
}
