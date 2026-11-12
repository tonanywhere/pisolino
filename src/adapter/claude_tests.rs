use serde_json::{json, Value};
use std::ffi::OsString;

pub(super) fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}

pub(super) fn record(event: &str, session_id: &str, extra: Value) -> Vec<u8> {
    let mut value = json!({
        "version": 1,
        "auth": "secret",
        "event": event,
        "session_id": session_id,
        "transcript_path": null,
        "prompt_id": null,
        "source": null,
        "reason": null,
        "notification_type": null,
        "background_tasks": null,
        "session_crons": null,
    });
    if let Some(extra) = extra.as_object() {
        for (key, extra) in extra {
            value[key] = extra.clone();
        }
    }
    serde_json::to_vec(&value).unwrap()
}
