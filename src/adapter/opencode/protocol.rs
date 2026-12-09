use crate::Result;
use serde_json::Value;

pub(super) const MAX_RECORD_BYTES: usize = 64 * 1024;
pub(super) const OPENCODE_PROTOCOL_VERSION: u64 = 1;

#[derive(Debug)]
pub(crate) struct OpencodeRecord {
    pub(super) version: Option<u64>,
    pub(super) major: Option<u64>,
    pub(super) record_type: Option<String>,
    pub(super) request_id: Option<String>,
    pub(super) seq: Option<u64>,
    pub(super) token: Option<String>,
    pub(super) session_id: Option<String>,
    pub(super) cwd: Option<String>,
    pub(super) saved_history: Option<bool>,
    pub(super) busy: Option<bool>,
}

impl OpencodeRecord {
    fn from_value(value: Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| "opencode lifecycle record must be a JSON object".to_string())?;
        let string = |name: &str| match object.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(value)) => Ok(Some(value.clone())),
            Some(_) => Err(format!(
                "opencode lifecycle field {name} must be a string or null"
            )),
        };
        let boolean = |name: &str| match object.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bool(value)) => Ok(Some(*value)),
            Some(_) => Err(format!(
                "opencode lifecycle field {name} must be a boolean or null"
            )),
        };
        let count = |name: &str| match object.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Number(value)) => value.as_u64().map(Some).ok_or_else(|| {
                format!("opencode lifecycle field {name} must be an unsigned integer or null")
            }),
            Some(_) => Err(format!(
                "opencode lifecycle field {name} must be an unsigned integer or null"
            )),
        };
        Ok(Self {
            version: count("version")?,
            major: count("major")?,
            record_type: string("type")?,
            request_id: string("request_id")?,
            seq: count("seq")?,
            token: string("auth")?,
            session_id: string("session_id")?,
            cwd: string("cwd")?,
            saved_history: boolean("saved_history")?,
            busy: boolean("busy")?,
        })
    }
}

pub(super) struct OpencodeDecoder {
    pub(super) buffer: Vec<u8>,
    failed: bool,
}

impl OpencodeDecoder {
    pub(super) fn new() -> Self {
        Self {
            buffer: Vec::new(),
            failed: false,
        }
    }

    pub(super) fn push(&mut self, bytes: &[u8]) -> Result<Vec<OpencodeRecord>> {
        if self.failed {
            return Err("opencode lifecycle decoder is closed after an invalid record".into());
        }
        let mut records = Vec::new();
        let mut offset = 0;
        while offset < bytes.len() {
            let line_end = bytes[offset..]
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(bytes.len(), |relative| offset + relative);
            let line = &bytes[offset..line_end];
            if self.buffer.len() + line.len() > MAX_RECORD_BYTES {
                self.failed = true;
                self.buffer.clear();
                return Err("opencode lifecycle record exceeds 64 KiB".into());
            }
            self.buffer.extend_from_slice(line);
            if line_end < bytes.len() {
                if self.buffer.last() == Some(&b'\r') {
                    self.buffer.pop();
                }
                if !self.buffer.is_empty() {
                    let value = match serde_json::from_slice::<Value>(&self.buffer) {
                        Ok(value) => value,
                        Err(error) => {
                            self.failed = true;
                            self.buffer.clear();
                            return Err(
                                format!("invalid opencode lifecycle record: {error}").into()
                            );
                        }
                    };
                    let record = match OpencodeRecord::from_value(value) {
                        Ok(record) => record,
                        Err(error) => {
                            self.failed = true;
                            self.buffer.clear();
                            return Err(error);
                        }
                    };
                    records.push(record);
                }
                self.buffer.clear();
                offset = line_end + 1;
            } else {
                offset = line_end;
            }
        }
        Ok(records)
    }
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
