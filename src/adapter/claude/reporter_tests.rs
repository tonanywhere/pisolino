use super::*;
use serde_json::{json, Value};

#[test]
fn reporter_reduces_payloads_and_drops_subagent_context() {
    let payload = json!({
        "session_id": "s",
        "transcript_path": "/tmp/t.jsonl",
        "cwd": "/tmp",
        "hook_event_name": "Stop",
        "prompt": "SECRET",
        "last_assistant_message": "SECRET",
        "background_tasks": [{"type": "shell"}],
        "session_crons": [],
    });
    let bytes = reduce(serde_json::to_vec(&payload).unwrap().as_slice(), "auth").unwrap();
    let reduced: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(reduced["auth"], "auth");
    assert_eq!(reduced["event"], "Stop");
    assert_eq!(reduced["transcript_path"], "/tmp/t.jsonl");
    assert_eq!(reduced["background_tasks"], 1);
    assert_eq!(reduced["session_crons"], 0);
    assert!(reduced.get("prompt").is_none());
    assert!(reduced.get("last_assistant_message").is_none());

    let mut subagent = payload.clone();
    subagent["agent_id"] = json!("sub");
    assert!(reduce(serde_json::to_vec(&subagent).unwrap().as_slice(), "auth").is_none());
    assert!(reduce(b"not-json", "auth").is_none());
    let mut unsubscribed = payload;
    unsubscribed["hook_event_name"] = json!("PreToolUse");
    assert!(reduce(
        serde_json::to_vec(&unsubscribed).unwrap().as_slice(),
        "auth"
    )
    .is_none());
}

#[test]
fn hook_command_quotes_and_strips_only_a_replaced_path() {
    assert_eq!(quote_exe("/tmp/pisolino"), "'/tmp/pisolino' __claude-hook");
    assert_eq!(quote_exe("/tmp/it's"), "'/tmp/it'\\''s' __claude-hook");

    assert_eq!(reporter_path("/tmp/pisolino"), ("/tmp/pisolino", false));

    let directory = tempfile::tempdir().unwrap();
    let deleted_name = directory.path().join("pisolino (deleted)");
    std::fs::write(&deleted_name, b"").unwrap();
    let deleted_text = deleted_name.to_string_lossy().into_owned();
    assert_eq!(reporter_path(&deleted_text), (deleted_text.as_str(), true));

    let replaced = directory.path().join("pisolino");
    std::fs::write(&replaced, b"").unwrap();
    let replaced_text = replaced.to_string_lossy().into_owned();
    let with_suffix = format!("{replaced_text} (deleted)");
    assert_eq!(reporter_path(&with_suffix), (replaced_text.as_str(), true));
}
