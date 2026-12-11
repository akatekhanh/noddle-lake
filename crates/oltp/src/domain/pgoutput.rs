//! Decoder for the `pgoutput` logical replication protocol, version 1 (the
//! output plugin built into Postgres core; no extension needed). Each message
//! is one row of `pg_logical_slot_peek_binary_changes`.
//!
//! Wire format (Postgres docs, "Logical Replication Message Formats"):
//! integers are big-endian, strings are NUL-terminated, and tuple values come
//! in text format unless the `binary` option is set (it never is here).

use super::DomainError;
use super::lsn::Lsn;

/// One column value of a tuple.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Null,
    /// An unchanged TOASTed value the update did not repeat.
    Unchanged,
    /// The value in Postgres text format.
    Text(String),
}

pub type Tuple = Vec<Value>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationColumn {
    pub name: String,
    /// Part of the replica identity (the primary key by default).
    pub key: bool,
}

/// The shape of a table, sent before its first change in a decoding session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relation {
    pub id: u32,
    pub schema: String,
    pub table: String,
    pub columns: Vec<RelationColumn>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Begin,
    /// `end_lsn` is the end of the commit record: a slot advanced to it never
    /// decodes this transaction again.
    Commit {
        end_lsn: Lsn,
    },
    Relation(Relation),
    Insert {
        relation: u32,
        new: Tuple,
    },
    /// `old` is the replica-identity key ('K') or the full old row ('O'),
    /// present only when the key changed or identity is FULL.
    Update {
        relation: u32,
        old: Option<Tuple>,
        new: Tuple,
    },
    Delete {
        relation: u32,
        old: Tuple,
    },
    Truncate {
        relations: Vec<u32>,
    },
    /// Origin, type and logical messages: nothing to apply.
    Ignored,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

fn truncated() -> DomainError {
    DomainError::Invalid("pgoutput message is truncated".into())
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], DomainError> {
        let end = self.at.checked_add(n).ok_or_else(truncated)?;
        let slice = self.bytes.get(self.at..end).ok_or_else(truncated)?;
        self.at = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, DomainError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, DomainError> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, DomainError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self) -> Result<u64, DomainError> {
        let hi = u64::from(self.u32()?);
        let lo = u64::from(self.u32()?);
        Ok((hi << 32) | lo)
    }

    fn string(&mut self) -> Result<String, DomainError> {
        let rest = self.bytes.get(self.at..).ok_or_else(truncated)?;
        let len = rest.iter().position(|b| *b == 0).ok_or_else(truncated)?;
        let text = String::from_utf8_lossy(&rest[..len]).into_owned();
        self.at += len + 1;
        Ok(text)
    }

    fn tuple(&mut self) -> Result<Tuple, DomainError> {
        let count = self.u16()?;
        let mut values = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            values.push(match self.u8()? {
                b'n' => Value::Null,
                b'u' => Value::Unchanged,
                b't' => {
                    let len = usize::try_from(self.u32()?).map_err(|_| truncated())?;
                    Value::Text(String::from_utf8_lossy(self.take(len)?).into_owned())
                }
                other => return Err(unexpected("tuple value", other)),
            });
        }
        Ok(values)
    }
}

fn unexpected(what: &str, byte: u8) -> DomainError {
    DomainError::Invalid(format!(
        "pgoutput: unexpected {what} tag {:?}",
        char::from(byte)
    ))
}

/// Decode one pgoutput message.
pub fn decode(bytes: &[u8]) -> Result<Message, DomainError> {
    let mut r = Reader { bytes, at: 0 };
    match r.u8()? {
        b'B' => Ok(Message::Begin),
        b'C' => {
            let _flags = r.u8()?;
            let _commit_lsn = r.u64()?;
            Ok(Message::Commit {
                end_lsn: Lsn(r.u64()?),
            })
        }
        b'R' => relation(&mut r).map(Message::Relation),
        b'I' => {
            let relation = r.u32()?;
            expect(&mut r, b'N')?;
            Ok(Message::Insert {
                relation,
                new: r.tuple()?,
            })
        }
        b'U' => update(&mut r),
        b'D' => {
            let relation = r.u32()?;
            match r.u8()? {
                b'K' | b'O' => Ok(Message::Delete {
                    relation,
                    old: r.tuple()?,
                }),
                other => Err(unexpected("delete", other)),
            }
        }
        b'T' => truncate(&mut r),
        b'O' | b'Y' | b'M' => Ok(Message::Ignored),
        other => Err(unexpected("message", other)),
    }
}

fn expect(r: &mut Reader<'_>, tag: u8) -> Result<(), DomainError> {
    match r.u8()? {
        t if t == tag => Ok(()),
        other => Err(unexpected("tuple", other)),
    }
}

fn relation(r: &mut Reader<'_>) -> Result<Relation, DomainError> {
    let id = r.u32()?;
    let schema = r.string()?;
    let table = r.string()?;
    let _replica_identity = r.u8()?;
    let count = r.u16()?;
    let mut columns = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let flags = r.u8()?;
        let name = r.string()?;
        let _type_oid = r.u32()?;
        let _type_modifier = r.u32()?;
        columns.push(RelationColumn {
            name,
            key: flags & 1 == 1,
        });
    }
    Ok(Relation {
        id,
        schema,
        table,
        columns,
    })
}

fn update(r: &mut Reader<'_>) -> Result<Message, DomainError> {
    let relation = r.u32()?;
    let (old, new) = match r.u8()? {
        b'K' | b'O' => {
            let old = r.tuple()?;
            expect(r, b'N')?;
            (Some(old), r.tuple()?)
        }
        b'N' => (None, r.tuple()?),
        other => return Err(unexpected("update", other)),
    };
    Ok(Message::Update { relation, old, new })
}

fn truncate(r: &mut Reader<'_>) -> Result<Message, DomainError> {
    let count = r.u32()?;
    let _options = r.u8()?;
    let mut relations = Vec::new();
    for _ in 0..count {
        relations.push(r.u32()?);
    }
    Ok(Message::Truncate { relations })
}

/// Encoders that mirror the decoder, for tests here and in crates that feed
/// changes through it (feature `test-support`).
#[cfg(any(test, feature = "test-support"))]
pub mod encode {
    use super::Value;

    fn tuple(out: &mut Vec<u8>, values: &[Value]) {
        out.extend_from_slice(&(values.len() as u16).to_be_bytes());
        for v in values {
            match v {
                Value::Null => out.push(b'n'),
                Value::Unchanged => out.push(b'u'),
                Value::Text(t) => {
                    out.push(b't');
                    out.extend_from_slice(&(t.len() as u32).to_be_bytes());
                    out.extend_from_slice(t.as_bytes());
                }
            }
        }
    }

    pub fn text(v: &str) -> Value {
        Value::Text(v.to_string())
    }

    pub fn begin() -> Vec<u8> {
        let mut out = vec![b'B'];
        out.extend_from_slice(&[0; 20]);
        out
    }

    pub fn commit(end_lsn: u64) -> Vec<u8> {
        let mut out = vec![b'C', 0];
        out.extend_from_slice(&(end_lsn - 8).to_be_bytes());
        out.extend_from_slice(&end_lsn.to_be_bytes());
        out.extend_from_slice(&0u64.to_be_bytes());
        out
    }

    /// `columns`: (name, is key).
    pub fn relation(id: u32, schema: &str, table: &str, columns: &[(&str, bool)]) -> Vec<u8> {
        let mut out = vec![b'R'];
        out.extend_from_slice(&id.to_be_bytes());
        for s in [schema, table] {
            out.extend_from_slice(s.as_bytes());
            out.push(0);
        }
        out.push(b'd');
        out.extend_from_slice(&(columns.len() as u16).to_be_bytes());
        for (name, key) in columns {
            out.push(u8::from(*key));
            out.extend_from_slice(name.as_bytes());
            out.push(0);
            out.extend_from_slice(&25u32.to_be_bytes());
            out.extend_from_slice(&u32::MAX.to_be_bytes());
        }
        out
    }

    pub fn insert(id: u32, new: &[Value]) -> Vec<u8> {
        let mut out = vec![b'I'];
        out.extend_from_slice(&id.to_be_bytes());
        out.push(b'N');
        tuple(&mut out, new);
        out
    }

    pub fn update(id: u32, old_key: Option<&[Value]>, new: &[Value]) -> Vec<u8> {
        let mut out = vec![b'U'];
        out.extend_from_slice(&id.to_be_bytes());
        if let Some(old) = old_key {
            out.push(b'K');
            tuple(&mut out, old);
        }
        out.push(b'N');
        tuple(&mut out, new);
        out
    }

    pub fn delete(id: u32, old_key: &[Value]) -> Vec<u8> {
        let mut out = vec![b'D'];
        out.extend_from_slice(&id.to_be_bytes());
        out.push(b'K');
        tuple(&mut out, old_key);
        out
    }

    pub fn truncate(ids: &[u32]) -> Vec<u8> {
        let mut out = vec![b'T'];
        out.extend_from_slice(&(ids.len() as u32).to_be_bytes());
        out.push(0);
        for id in ids {
            out.extend_from_slice(&id.to_be_bytes());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::encode::{begin, commit, delete, insert, relation, text, truncate, update};
    use super::*;

    // covers("AC-OLTP-02")
    #[test]
    fn decodes_every_message_a_feed_applies() {
        let rel = decode(&relation(
            7,
            "public",
            "orders",
            &[("id", true), ("v", false)],
        ))
        .unwrap();
        let Message::Relation(rel) = rel else {
            panic!("relation")
        };
        assert_eq!((rel.id, rel.table.as_str()), (7, "orders"));
        assert!(rel.columns[0].key && !rel.columns[1].key);
        let ins = decode(&insert(7, &[text("1"), Value::Null])).unwrap();
        assert_eq!(
            ins,
            Message::Insert {
                relation: 7,
                new: vec![text("1"), Value::Null]
            }
        );
        let upd = decode(&update(
            7,
            Some(&[text("1")]),
            &[text("2"), Value::Unchanged],
        ))
        .unwrap();
        assert!(matches!(upd, Message::Update { old: Some(_), .. }));
        let del = decode(&delete(7, &[text("2"), Value::Null])).unwrap();
        assert!(matches!(del, Message::Delete { relation: 7, .. }));
        assert_eq!(
            decode(&commit(0x100)).unwrap(),
            Message::Commit {
                end_lsn: Lsn(0x100)
            }
        );
        assert_eq!(decode(&begin()).unwrap(), Message::Begin);
        assert_eq!(
            decode(&truncate(&[7])).unwrap(),
            Message::Truncate { relations: vec![7] }
        );
    }

    #[test]
    fn refuses_truncated_or_unknown_messages() {
        let mut ins = insert(7, &[text("12345")]);
        ins.truncate(ins.len() - 2);
        assert!(decode(&ins).is_err());
        assert!(decode(b"Z").is_err());
        assert!(decode(b"").is_err());
    }
}
