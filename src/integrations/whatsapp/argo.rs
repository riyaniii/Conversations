use std::collections::HashMap;

use serde_json::{Map, Value};

#[derive(Clone, Debug)]
pub enum Wire {
    Id,
    Text,
    Enum(&'static str),
    Record(Vec<(&'static str, Wire)>),
    Strict(Vec<(&'static str, Wire)>),
    List(Box<Wire>),
    Absent,
}

impl Wire {
    pub fn record(fields: &[(&'static str, Wire)]) -> Self {
        Self::Record(fields.to_vec())
    }

    pub fn list(item: Wire) -> Self {
        Self::List(Box::new(item))
    }
}

const NULL: i64 = -1;
const ABSENT: i64 = -2;
const ERROR: i64 = -3;
const FIRST_BACKREFERENCE: i64 = -4;

const SELF_DESCRIBING: u64 = 1 << 1;
const INLINE_EVERYTHING: u64 = 1 << 0;
const NULL_TERMINATED: u64 = 1 << 4;
const USER_FLAGS: u64 = 1 << 6;

#[derive(Debug, PartialEq, Eq)]
pub enum ArgoError {
    Truncated,
    Unsupported(&'static str),
    Mismatch(String),
    ServerErrors,
}

impl std::fmt::Display for ArgoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Truncated => f.write_str("the reply ended early"),
            Self::Unsupported(what) => write!(f, "the reply uses {what}, which is not supported"),
            Self::Mismatch(what) => write!(f, "the reply does not match the expected shape: {what}"),
            Self::ServerErrors => f.write_str("the server answered with errors"),
        }
    }
}

impl std::error::Error for ArgoError {}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn varint(&mut self) -> Result<u64, ArgoError> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *self.bytes.get(self.at).ok_or(ArgoError::Truncated)?;
            self.at += 1;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(ArgoError::Mismatch("an overlong number".into()))
    }

    fn label(&mut self) -> Result<i64, ArgoError> {
        let raw = self.varint()?;
        Ok(((raw >> 1) as i64) ^ -((raw & 1) as i64))
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8], ArgoError> {
        let end = self.at.checked_add(length).ok_or(ArgoError::Truncated)?;
        let slice = self.bytes.get(self.at..end).ok_or(ArgoError::Truncated)?;
        self.at = end;
        Ok(slice)
    }

    fn done(&self) -> bool {
        self.at == self.bytes.len()
    }
}

struct Block<'a> {
    cursor: Cursor<'a>,
    seen: Vec<String>,
}

struct Message<'a> {
    blocks: Vec<Block<'a>>,
    keys: HashMap<&'static str, usize>,
    core: Cursor<'a>,
    null_terminated: bool,
}

pub struct Parts<'a> {
    flags: u64,
    blocks: Vec<&'a [u8]>,
    core: &'a [u8],
}

pub fn split(bytes: &[u8]) -> Result<Parts<'_>, ArgoError> {
    let mut cursor = Cursor::new(bytes);
    let flags = cursor.varint()?;
    if flags & INLINE_EVERYTHING != 0 {
        return Err(ArgoError::Unsupported("inline values"));
    }
    if flags & SELF_DESCRIBING != 0 {
        return Err(ArgoError::Unsupported("self-describing values"));
    }
    if flags & USER_FLAGS != 0 {
        cursor.varint()?;
    }
    let mut sections = Vec::new();
    while !cursor.done() {
        let length = cursor.label()?;
        let length = usize::try_from(length).map_err(|_| ArgoError::Mismatch("a negative block length".into()))?;
        sections.push(cursor.take(length)?);
    }
    let core = sections.pop().ok_or(ArgoError::Truncated)?;
    Ok(Parts { flags, blocks: sections, core })
}

impl<'a> Message<'a> {
    fn new(parts: &Parts<'a>) -> Self {
        Self {
            blocks: parts
                .blocks
                .iter()
                .map(|bytes| Block { cursor: Cursor::new(bytes), seen: Vec::new() })
                .collect(),
            keys: HashMap::new(),
            core: Cursor::new(parts.core),
            null_terminated: parts.flags & NULL_TERMINATED != 0,
        }
    }

    fn block(&mut self, key: &'static str) -> Result<usize, ArgoError> {
        if let Some(index) = self.keys.get(key) {
            return Ok(*index);
        }
        let index = self.keys.len();
        if index >= self.blocks.len() {
            return Err(ArgoError::Mismatch(format!("no block left for {key}")));
        }
        self.keys.insert(key, index);
        Ok(index)
    }

    fn scalar(&mut self, key: &'static str, label: i64) -> Result<Value, ArgoError> {
        let index = self.block(key)?;
        let null_terminated = self.null_terminated;
        let block = &mut self.blocks[index];
        if label <= FIRST_BACKREFERENCE {
            let position = usize::try_from(FIRST_BACKREFERENCE - label).map_err(|_| ArgoError::Truncated)?;
            let text = block
                .seen
                .get(position)
                .ok_or_else(|| ArgoError::Mismatch(format!("an unknown backreference in {key}")))?;
            return Ok(Value::String(text.clone()));
        }
        let length = usize::try_from(label).map_err(|_| ArgoError::Mismatch(format!("label {label} for {key}")))?;
        let bytes = block.cursor.take(length)?;
        if null_terminated {
            block.cursor.take(1)?;
        }
        let text = std::str::from_utf8(bytes)
            .map_err(|_| ArgoError::Mismatch(format!("text in {key} that is not UTF-8")))?
            .to_owned();
        block.seen.push(text.clone());
        Ok(Value::String(text))
    }

    fn field(&mut self, wire: &Wire) -> Result<Option<Value>, ArgoError> {
        if let Wire::Strict(fields) = wire {
            return self.fields(fields).map(Some);
        }
        let label = self.core.label()?;
        match (wire, label) {
            (Wire::Absent, ABSENT) => Ok(None),
            (Wire::Absent, other) => Err(ArgoError::Mismatch(format!("label {other} where nothing was expected"))),
            (_, ABSENT) => Ok(None),
            (_, NULL) => Ok(Some(Value::Null)),
            (_, ERROR) => Err(ArgoError::ServerErrors),
            (Wire::Id, label) => self.scalar("ID", label).map(Some),
            (Wire::Text, label) => self.scalar("String", label).map(Some),
            (Wire::Enum(key), label) => self.scalar(key, label).map(Some),
            (Wire::Record(fields), 0) => self.fields(fields).map(Some),
            (Wire::Record(_), other) => Err(ArgoError::Mismatch(format!("label {other} before a record"))),
            (Wire::List(item), length) if length >= 0 => {
                let mut items = Vec::new();
                for _ in 0..length {
                    items.push(self.field(item)?.unwrap_or(Value::Null));
                }
                Ok(Some(Value::Array(items)))
            }
            (Wire::List(_), other) => Err(ArgoError::Mismatch(format!("label {other} before a list"))),
            (Wire::Strict(_), _) => unreachable!(),
        }
    }

    fn fields(&mut self, fields: &[(&'static str, Wire)]) -> Result<Value, ArgoError> {
        let mut map = Map::new();
        for (name, wire) in fields {
            if let Some(value) = self.field(wire)? {
                map.insert((*name).to_owned(), value);
            }
        }
        Ok(Value::Object(map))
    }

    fn finished(&self) -> bool {
        self.core.done() && self.blocks.iter().all(|block| block.cursor.done())
    }
}

pub fn decode(bytes: &[u8], data: &Wire) -> Result<Value, ArgoError> {
    let parts = split(bytes)?;
    let mut message = Message::new(&parts);
    let data = message.field(data)?.unwrap_or(Value::Null);
    match message.core.label()? {
        ABSENT | NULL => {}
        _ => return Err(ArgoError::ServerErrors),
    }
    if !message.core.done() {
        match message.core.label()? {
            ABSENT | NULL => {}
            _ => return Err(ArgoError::Unsupported("response extensions")),
        }
    }
    if !message.finished() {
        return Err(ArgoError::Mismatch("bytes were left over".into()));
    }
    Ok(data)
}

pub fn decode_first(bytes: &[u8], candidates: &[Wire], accept: impl Fn(&Value) -> bool) -> Result<Value, ArgoError> {
    let mut last = ArgoError::Mismatch("no shape to try".into());
    for wire in candidates {
        match decode(bytes, wire) {
            Ok(value) if accept(&value) => return Ok(value),
            Ok(_) => last = ArgoError::Mismatch("values out of range".into()),
            Err(ArgoError::ServerErrors) => return Err(ArgoError::ServerErrors),
            Err(error) => last = error,
        }
    }
    Err(last)
}

pub fn leading_id(bytes: &[u8]) -> Result<Option<String>, ArgoError> {
    let parts = split(bytes)?;
    let mut core = Cursor::new(parts.core);
    if core.label()? != 0 {
        return Ok(None);
    }
    if core.label()? != 0 {
        return Ok(None);
    }
    let length = core.label()?;
    let Ok(length) = usize::try_from(length) else {
        return Ok(None);
    };
    let block = parts.blocks.first().ok_or(ArgoError::Truncated)?;
    let id = block.get(..length).ok_or(ArgoError::Truncated)?;
    Ok(std::str::from_utf8(id).ok().map(str::to_owned))
}

pub fn succeeded(bytes: &[u8]) -> Result<bool, ArgoError> {
    let parts = split(bytes)?;
    let mut core = Cursor::new(parts.core);
    Ok(core.label()? == 0 && core.label()? == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zigzag(value: i64) -> Vec<u8> {
        let mut raw = ((value << 1) ^ (value >> 63)) as u64;
        let mut out = Vec::new();
        loop {
            let byte = (raw & 0x7f) as u8;
            raw >>= 7;
            if raw == 0 {
                out.push(byte);
                return out;
            }
            out.push(byte | 0x80);
        }
    }

    fn message(blocks: &[&[u8]], core: &[i64]) -> Vec<u8> {
        let mut out = vec![0x04];
        for block in blocks {
            out.extend(zigzag(block.len() as i64));
            out.extend(*block);
        }
        let core: Vec<u8> = core.iter().flat_map(|label| zigzag(*label)).collect();
        out.extend(zigzag(core.len() as i64));
        out.extend(core);
        out
    }

    fn username() -> Wire {
        Wire::record(&[(
            "xwa2_username_get",
            Wire::record(&[(
                "username_info",
                Wire::record(&[("username", Wire::Text), ("state", Wire::Enum("UsernameState")), ("pin", Wire::Text)]),
            )]),
        )])
    }

    #[test]
    fn reads_a_username_reply_in_query_order() {
        let bytes = message(&[b"someone1234", b"RESERVED"], &[0, 0, 0, 7, 8, 4, ABSENT, ABSENT]);
        let value = decode(&bytes, &username()).unwrap();
        let info = &value["xwa2_username_get"]["username_info"];
        assert_eq!(info["username"], "someone");
        assert_eq!(info["state"], "RESERVED");
        assert_eq!(info["pin"], "1234");
    }

    #[test]
    fn rejects_a_shape_that_leaves_bytes_unread() {
        let bytes = message(&[b"someone1234", b"RESERVED"], &[0, 0, 0, 7, 8, 4, ABSENT, ABSENT]);
        let short = Wire::record(&[(
            "xwa2_username_get",
            Wire::record(&[("username_info", Wire::record(&[("username", Wire::Text), ("state", Wire::Enum("UsernameState"))]))]),
        )]);
        assert!(decode(&bytes, &short).is_err());
    }

    #[test]
    fn follows_backreferences_within_a_block() {
        let wire = Wire::record(&[("items", Wire::list(Wire::Text))]);
        let bytes = message(&[b"abc"], &[0, 3, 3, FIRST_BACKREFERENCE, NULL, ABSENT, ABSENT]);
        let value = decode(&bytes, &wire).unwrap();
        assert_eq!(value["items"], serde_json::json!(["abc", "abc", null]));
    }

    #[test]
    fn nulls_and_absent_fields_are_kept_apart() {
        let wire = Wire::record(&[("gone", Wire::Absent), ("empty", Wire::Text), ("list", Wire::list(Wire::Id))]);
        let bytes = message(&[], &[0, ABSENT, NULL, 0, ABSENT, ABSENT]);
        let value = decode(&bytes, &wire).unwrap();
        assert!(value.get("gone").is_none());
        assert_eq!(value["empty"], Value::Null);
        assert_eq!(value["list"], serde_json::json!([]));
    }

    #[test]
    fn server_errors_are_reported() {
        let wire = Wire::record(&[("x", Wire::Text)]);
        let bytes = message(&[], &[NULL, 0]);
        assert_eq!(decode(&bytes, &wire), Err(ArgoError::ServerErrors));
    }

    #[test]
    fn the_first_accepted_candidate_wins() {
        let bytes = message(&[b"ON", b"MUTE"], &[0, 0, 2, 4, ABSENT, ABSENT]);
        let candidates = [
            Wire::record(&[("s", Wire::record(&[("type", Wire::Enum("Type")), ("value", Wire::Enum("Value"))]))]),
            Wire::record(&[("s", Wire::record(&[("value", Wire::Enum("Value")), ("type", Wire::Enum("Type"))]))]),
        ];
        let value = decode_first(&bytes, &candidates, |value| value["s"]["value"] == "ON").unwrap();
        assert_eq!(value["s"]["type"], "MUTE");
    }

    #[test]
    fn finds_the_leading_id_and_success() {
        let bytes = message(&[b"1@newsletter", b"ACTIVE"], &[0, 0, 12, 0, 6, ABSENT, ABSENT]);
        assert_eq!(leading_id(&bytes).unwrap().as_deref(), Some("1@newsletter"));
        assert!(succeeded(&bytes).unwrap());
        let failed = message(&[], &[0, NULL, ABSENT, ABSENT]);
        assert!(!succeeded(&failed).unwrap());
    }
}
