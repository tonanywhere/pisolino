use crate::Result;
use serde_json::Value;

pub(super) const MAX_RECORD_BYTES: usize = 64 * 1024;
pub(super) const OMP_PROTOCOL_VERSION: u64 = 1;

#[derive(Debug)]
pub(crate) struct OmpRecord {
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
    pub(super) queued_messages: Option<u64>,
    pub(super) running_jobs: Option<u64>,
    pub(super) running_subagents: Option<u64>,
    pub(super) pending_deliveries: Option<u64>,
}

impl OmpRecord {
    fn from_value(value: Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| "OMP lifecycle record must be a JSON object".to_string())?;
        let string = |name: &str| object.get(name).and_then(Value::as_str).map(str::to_owned);
        let boolean = |name: &str| {
            object.get(name).and_then(|value| {
                if value.is_null() {
                    None
                } else {
                    value.as_bool()
                }
            })
        };
        let count = |name: &str| {
            object.get(name).and_then(|value| {
                if value.is_null() {
                    None
                } else {
                    value.as_u64()
                }
            })
        };
        Ok(Self {
            version: count("version"),
            record_type: string("type"),
            request_id: string("request_id"),
            seq: count("seq"),
            token: string("auth"),
            session_id: string("session_id"),
            session_file: string("session_file"),
            cwd: string("cwd"),
            saved_history: boolean("saved_history"),
            busy: boolean("busy"),
            queued_messages: count("queued_messages"),
            running_jobs: count("running_jobs"),
            running_subagents: count("running_subagents"),
            pending_deliveries: count("pending_deliveries"),
        })
    }
}

pub(super) struct OmpDecoder {
    pub(super) buffer: Vec<u8>,
    failed: bool,
}

impl OmpDecoder {
    pub(super) fn new() -> Self {
        Self {
            buffer: Vec::new(),
            failed: false,
        }
    }

    pub(super) fn push(&mut self, bytes: &[u8]) -> Result<Vec<OmpRecord>> {
        if self.failed {
            return Err("OMP lifecycle decoder is closed after an invalid record".into());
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
                return Err("OMP lifecycle record exceeds 64 KiB".into());
            }
            self.buffer.extend_from_slice(line);
            if line_end < bytes.len() {
                if self.buffer.last() == Some(&b'\r') {
                    self.buffer.pop();
                }
                if !self.buffer.is_empty() {
                    let value = serde_json::from_slice::<Value>(&self.buffer).map_err(|error| {
                        self.failed = true;
                        format!("invalid OMP lifecycle record: {error}")
                    })?;
                    let record = OmpRecord::from_value(value).inspect_err(|_| {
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
            return Err("OMP lifecycle record exceeds 64 KiB".into());
        }
        Ok(records)
    }
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
