//! Defensive removal of a provider key from anything going back to the
//! caller: whole texts, and streams whose chunks may split the key.

/// What replaces a key wherever it shows up.
pub const REDACTED: &[u8] = b"[REDACTED]";

/// `text` with every occurrence of `secret` replaced.
pub fn redact_text(text: &str, secret: &str) -> String {
    if secret.is_empty() {
        return text.to_string();
    }
    text.replace(secret, "[REDACTED]")
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Redacts a byte stream: holds back the last `secret.len() - 1` bytes of
/// each chunk so a key split across chunks is still caught.
pub struct StreamRedactor {
    secret: Vec<u8>,
    pending: Vec<u8>,
}

impl StreamRedactor {
    pub fn new(secret: &str) -> Self {
        Self {
            secret: secret.as_bytes().to_vec(),
            pending: Vec::new(),
        }
    }

    fn replace_all(&mut self) {
        if self.secret.is_empty() {
            return;
        }
        let mut out = Vec::with_capacity(self.pending.len());
        let mut rest = self.pending.as_slice();
        while let Some(at) = find(rest, &self.secret) {
            out.extend_from_slice(&rest[..at]);
            out.extend_from_slice(REDACTED);
            rest = &rest[at + self.secret.len()..];
        }
        out.extend_from_slice(rest);
        self.pending = out;
    }

    /// The bytes safe to emit after `chunk`.
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<u8> {
        self.pending.extend_from_slice(chunk);
        self.replace_all();
        let keep = self.secret.len().saturating_sub(1).min(self.pending.len());
        let cut = self.pending.len() - keep;
        let tail = self.pending.split_off(cut);
        std::mem::replace(&mut self.pending, tail)
    }

    /// Whatever is held back, at the end of the stream.
    pub fn finish(mut self) -> Vec<u8> {
        self.replace_all();
        self.pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_a_key_split_across_chunks() {
        let mut r = StreamRedactor::new("sk-SECRET");
        let mut out = r.feed(b"data: sk-SE");
        out.extend(r.feed(b"CRET and more sk-"));
        out.extend(r.feed(b"SECRET"));
        out.extend(r.finish());
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "data: [REDACTED] and more [REDACTED]"
        );
    }

    #[test]
    fn passes_plain_text_through() {
        let mut r = StreamRedactor::new("k");
        assert_eq!(r.feed(b"abc"), b"abc");
        assert_eq!(redact_text("a sk-1 b", "sk-1"), "a [REDACTED] b");
        assert_eq!(redact_text("abc", ""), "abc");
    }
}
