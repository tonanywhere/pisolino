use crate::Result;
use serde_json::Value;

pub(super) const MAX_RECORD_BYTES: usize = 64 * 1024;
pub(super) const PI_PROTOCOL_VERSION: u64 = 1;

#[derive(Debug)]
pub(crate) struct PiRecord {
    pub(super) version: Option<u64>,
    pub(super) record_type: Option<String>,
    pub(super) request_id: Option<String>,
    pub(super) seq: Option<u64>,
    pub(super) token: Option<String>,
    pub(super) session_id: Option<String>,
    pub(super) session_file: Option<String>,
    pub(super) cwd: Option<String>,
    pub(super) saved_history: Option<bool>,
    pub(super) busy: Option<bool>,
}

impl PiRecord {
    fn from_value(value: Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| "pi lifecycle record must be a JSON object".to_string())?;
        let string = |name: &str| object.get(name).and_then(Value::as_str).map(str::to_owned);
        let number = |name: &str| {
            object.get(name).and_then(|value| {
                if value.is_null() {
                    None
                } else {
                    value.as_u64()
                }
            })
        };
        let boolean = |name: &str| {
            object.get(name).and_then(|value| {
                if value.is_null() {
                    None
                } else {
                    value.as_bool()
                }
            })
        };
        Ok(Self {
            version: number("version"),
            record_type: string("type"),
            request_id: string("request_id"),
            seq: number("seq"),
            token: string("auth"),
            session_id: string("session_id"),
            session_file: string("session_file"),
            cwd: string("cwd"),
            saved_history: boolean("saved_history"),
            busy: boolean("busy"),
        })
    }
}

pub(super) struct PiDecoder {
    pub(super) buffer: Vec<u8>,
    failed: bool,
}

impl PiDecoder {
    pub(super) fn new() -> Self {
        Self {
            buffer: Vec::new(),
            failed: false,
        }
    }

    pub(super) fn push(&mut self, bytes: &[u8]) -> Result<Vec<PiRecord>> {
        if self.failed {
            return Err("pi lifecycle decoder is closed after an invalid record".into());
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
                return Err("pi lifecycle record exceeds 64 KiB".into());
            }
            self.buffer.extend_from_slice(line);
            if line_end < bytes.len() {
                if self.buffer.last() == Some(&b'\r') {
                    self.buffer.pop();
                }
                if !self.buffer.is_empty() {
                    let value = serde_json::from_slice::<Value>(&self.buffer).map_err(|error| {
                        self.failed = true;
                        format!("invalid pi lifecycle record: {error}")
                    })?;
                    let record = PiRecord::from_value(value).inspect_err(|_| {
                        self.failed = true;
                    })?;
                    records.push(record);
                }
                self.buffer.clear();
                offset = line_end + 1;
            } else {
                offset = line_end;
            }
        }
        if self.buffer.len() > MAX_RECORD_BYTES {
            self.failed = true;
            return Err("pi lifecycle record exceeds 64 KiB".into());
        }
        Ok(records)
    }
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
