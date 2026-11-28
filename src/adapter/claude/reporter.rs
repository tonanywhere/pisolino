use crate::Result;
use serde_json::{Map, Value};
use std::{io::Read, os::unix::net::UnixDatagram, time::Duration};

pub(super) const PROTOCOL_VERSION: u64 = 1;
pub(super) const REPORTER_ARG: &str = "__claude-hook";
pub(super) const SOCKET_ENV: &str = "PISOLINO_CLAUDE_SOCKET";
pub(super) const TOKEN_ENV: &str = "PISOLINO_CLAUDE_AUTH";

pub(super) const HOOK_EVENTS: &[&str] = &[
    "SessionStart",
    "UserPromptSubmit",
    "Stop",
    "StopFailure",
    "SessionEnd",
    "Notification",
];

fn string_field(object: &Map<String, Value>, key: &str) -> Value {
    object
        .get(key)
        .and_then(Value::as_str)
        .map_or(Value::Null, Value::from)
}

fn count_field(object: &Map<String, Value>, key: &str) -> Value {
    object
        .get(key)
        .and_then(Value::as_array)
        .map_or(Value::Null, |items| Value::from(items.len() as u64))
}

fn reduce(stdin: &[u8], token: &str) -> Option<Vec<u8>> {
    let value: Value = serde_json::from_slice(stdin).ok()?;
    let object = value.as_object()?;
    if object.contains_key("agent_id") {
        return None;
    }
    let session_id = object
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())?;
    let event = object.get("hook_event_name").and_then(Value::as_str)?;
    if !HOOK_EVENTS.contains(&event) {
        return None;
    }
    let record = serde_json::json!({
        "version": PROTOCOL_VERSION,
        "auth": token,
        "event": event,
        "session_id": session_id,
        "transcript_path": string_field(object, "transcript_path"),
        "prompt_id": string_field(object, "prompt_id"),
        "source": string_field(object, "source"),
        "reason": string_field(object, "reason"),
        "notification_type": string_field(object, "notification_type"),
        "background_tasks": count_field(object, "background_tasks"),
        "session_crons": count_field(object, "session_crons"),
    });
    serde_json::to_vec(&record).ok()
}

pub(super) fn reporter_main() -> Result<()> {
    let (Ok(socket_path), Ok(token)) = (std::env::var(SOCKET_ENV), std::env::var(TOKEN_ENV)) else {
        return Ok(());
    };
    let mut input = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut input);
    let Some(bytes) = reduce(&input, &token) else {
        return Ok(());
    };
    let Ok(datagram) = UnixDatagram::unbound() else {
        return Ok(());
    };
    let _ = datagram.set_write_timeout(Some(Duration::from_secs(1)));
    let _ = datagram.send_to(&bytes, socket_path);
    Ok(())
}

fn quote_exe(exe: &str) -> String {
    format!("'{}' {REPORTER_ARG}", exe.replace('\'', "'\\''"))
}

fn reporter_path(exe: &str) -> (&str, bool) {
    let path = exe
        .strip_suffix(" (deleted)")
        .filter(|path| std::path::Path::new(path).exists())
        .unwrap_or(exe);
    (path, std::path::Path::new(path).exists())
}

pub(super) fn hook_command() -> Result<(String, bool)> {
    let exe = std::env::current_exe()?;
    let text = exe.to_string_lossy();
    let (path, exists) = reporter_path(&text);
    if !exists {
        crate::debug::emit(&format!("hook reporter path is not usable: {path}"));
    }
    Ok((quote_exe(path), exists))
}

pub(super) fn settings_json(command: &str) -> Result<String> {
    let entry = || {
        serde_json::json!([{
            "hooks": [{"type": "command", "command": command}]
        }])
    };
    let mut hooks = Map::new();
    for event in HOOK_EVENTS.iter().filter(|event| **event != "Notification") {
        hooks.insert((*event).to_owned(), entry());
    }
    hooks.insert(
        "Notification".to_owned(),
        serde_json::json!([{
            "matcher": "idle_prompt",
            "hooks": [{"type": "command", "command": command}]
        }]),
    );
    Ok(serde_json::to_string(&serde_json::json!({"hooks": hooks}))?)
}

#[cfg(test)]
#[path = "reporter_tests.rs"]
mod tests;
