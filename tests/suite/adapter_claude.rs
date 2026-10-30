use crate::adapter::claude::*;
use crate::adapter::{AgentRuntime, AgentState, ResumeTarget, ShutdownAction};
use serde_json::{json, Value};
use std::{
    ffi::OsString,
    fs::File,
    os::unix::net::UnixDatagram,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}

fn record(event: &str, session_id: &str, extra: Value) -> Vec<u8> {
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

fn state() -> ClaudeState {
    ClaudeState::new("secret".into(), PathBuf::from("/work"))
}

fn started(session_id: &str) -> ClaudeState {
    let mut state = state();
    state.observe(&record(
        "SessionStart",
        session_id,
        json!({"source": "startup"}),
    ));
    state
}

fn completed(session_id: &str) -> ClaudeState {
    let mut state = started(session_id);
    state.observe(&record(
        "UserPromptSubmit",
        session_id,
        json!({"prompt_id": "p1"}),
    ));
    state.observe(&record(
        "Stop",
        session_id,
        json!({"prompt_id": "p1", "background_tasks": 0, "session_crons": 0}),
    ));
    state
}

#[test]
fn startup_without_a_turn_is_unknown() {
    let state = started("s");
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn stop_with_empty_arrays_is_idle_and_targets_the_launch_cwd() {
    let state = completed("s");
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(
        state.resume_target(),
        Some(&ResumeTarget {
            session_id: "s".into(),
            cwd: PathBuf::from("/work"),
        })
    );
}

#[test]
fn prompt_after_idle_is_busy_and_clears_the_target() {
    let mut state = completed("s");
    state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p2"})));
    assert_eq!(state.state(), AgentState::Busy);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn stop_blocks_on_background_tasks_and_on_missing_arrays() {
    for extra in [
        json!({"prompt_id": "p1", "background_tasks": 1, "session_crons": []}),
        json!({"prompt_id": "p1"}),
    ] {
        let mut state = started("s");
        state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p1"})));
        state.observe(&record("Stop", "s", extra));
        assert_eq!(state.state(), AgentState::Busy);
        assert_eq!(state.resume_target(), None);
    }
}

#[test]
fn stop_or_failure_for_another_prompt_never_ends_the_active_turn() {
    let mut state = completed("s");
    state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p2"})));
    state.observe(&record(
        "Stop",
        "s",
        json!({"prompt_id": "p1", "background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(state.state(), AgentState::Busy);
    assert_eq!(state.resume_target(), None);
    state.observe(&record(
        "Stop",
        "s",
        json!({"background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(state.state(), AgentState::Busy);
    state.observe(&record("StopFailure", "s", json!({"prompt_id": "p1"})));
    assert_eq!(state.state(), AgentState::Busy);

    let mut fresh = started("s");
    fresh.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p2"})));
    fresh.observe(&record("StopFailure", "s", json!({"prompt_id": "p2"})));
    assert_eq!(fresh.state(), AgentState::Unknown);
    fresh.observe(&record(
        "Stop",
        "s",
        json!({"prompt_id": "p2", "background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(fresh.state(), AgentState::Idle);
}

#[test]
fn a_failed_turn_never_keeps_saved_history() {
    let mut state = completed("s");
    state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p2"})));
    state.observe(&record("StopFailure", "s", json!({"prompt_id": "p2"})));
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn a_payload_without_prompt_ids_never_ends_a_turn() {
    let mut state = started("s");
    state.observe(&record("UserPromptSubmit", "s", json!({})));
    assert_eq!(state.state(), AgentState::Busy);
    state.observe(&record(
        "Stop",
        "s",
        json!({"background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(state.state(), AgentState::Busy);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn resume_session_start_is_idle() {
    let mut state = state();
    state.observe(&record("SessionStart", "s", json!({"source": "resume"})));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(state.resume_identity(), Some("s"));
}

#[test]
fn compact_session_start_keeps_a_busy_turn_busy() {
    let mut state = started("s");
    state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p1"})));
    state.observe(&record("SessionStart", "s", json!({"source": "compact"})));
    assert_eq!(state.state(), AgentState::Busy);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn foreign_session_events_never_replace_the_target() {
    let mut state = completed("s");
    for event in [
        "SessionStart",
        "UserPromptSubmit",
        "Stop",
        "StopFailure",
        "SessionEnd",
    ] {
        state.observe(&record(event, "other", json!({"prompt_id": "p9"})));
    }
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(state.resume_identity(), Some("s"));
    assert_eq!(
        state.resume_target(),
        Some(&ResumeTarget {
            session_id: "s".into(),
            cwd: PathBuf::from("/work"),
        })
    );
}

#[test]
fn a_fork_during_a_live_turn_is_ignored() {
    let mut state = completed("s");
    state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p2"})));
    state.observe(&record("SessionStart", "forked", json!({"source": "fork"})));
    assert_eq!(state.state(), AgentState::Busy);
    assert_eq!(state.resume_identity(), None);
}

#[test]
fn a_new_prompt_invalidates_previous_saved_history() {
    let mut state = completed("s");
    state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p2"})));
    state.observe(&record(
        "Notification",
        "s",
        json!({"notification_type": "idle_prompt", "prompt_id": "p2"}),
    ));
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn a_fork_session_start_switches_a_confirmed_target() {
    let mut state = completed("s");
    state.observe(&record("SessionStart", "forked", json!({"source": "fork"})));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(state.resume_identity(), Some("forked"));
}

#[test]
fn a_cleared_session_readopts_on_the_next_event() {
    let mut state = completed("old");
    state.observe(&record("SessionEnd", "old", json!({"reason": "clear"})));
    assert_eq!(state.state(), AgentState::Unknown);
    // A late event from the old session must not adopt an identity.
    state.observe(&record("Stop", "old", json!({"prompt_id": "p1"})));
    assert_eq!(state.resume_identity(), None);
    state.observe(&record(
        "UserPromptSubmit",
        "new",
        json!({"prompt_id": "p2"}),
    ));
    assert_eq!(state.state(), AgentState::Busy);
    state.observe(&record(
        "Stop",
        "new",
        json!({"prompt_id": "p2", "background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(state.resume_identity(), Some("new"));
}

#[test]
fn session_end_clear_drops_the_target_but_a_normal_end_keeps_it() {
    let mut state = completed("s");
    let target = state.resume_target().cloned();
    state.observe(&record(
        "SessionEnd",
        "s",
        json!({"reason": "prompt_input_exit"}),
    ));
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), target.as_ref());

    let mut state = completed("s");
    state.observe(&record("SessionEnd", "s", json!({"reason": "clear"})));
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn idle_prompt_ends_only_the_turn_it_names() {
    let mut state = started("s");
    state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p1"})));
    state.observe(&record(
        "Notification",
        "s",
        json!({"notification_type": "idle_prompt", "prompt_id": "stale"}),
    ));
    assert_eq!(state.state(), AgentState::Busy);
    state.observe(&record(
        "Notification",
        "s",
        json!({"notification_type": "idle_prompt", "prompt_id": "p1"}),
    ));
    // The notification ends the turn but never proves saved history.
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);

    // After a real Stop it changes nothing: the turn is already saved.
    let mut state = completed("s");
    state.observe(&record(
        "Notification",
        "s",
        json!({"notification_type": "idle_prompt", "prompt_id": "p1"}),
    ));
    assert_eq!(state.state(), AgentState::Idle);
}

#[test]
fn idle_prompt_without_a_prompt_never_proves_saved_history() {
    let mut state = started("s");
    state.observe(&record(
        "Notification",
        "s",
        json!({"notification_type": "idle_prompt"}),
    ));
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);

    // A resumed session is already idle; an unprompted notification keeps it.
    let mut resumed = ClaudeState::new("secret".into(), PathBuf::from("/work"));
    resumed.observe(&record("SessionStart", "s", json!({"source": "resume"})));
    resumed.observe(&record(
        "Notification",
        "s",
        json!({"notification_type": "idle_prompt"}),
    ));
    assert_eq!(resumed.state(), AgentState::Idle);
}

#[test]
fn records_with_the_wrong_auth_or_version_change_nothing() {
    let mut state = completed("s");
    let stale = json!({
        "version": 2,
        "auth": "secret",
        "event": "UserPromptSubmit",
        "session_id": "s",
    });
    state.observe(serde_json::to_vec(&stale).unwrap().as_slice());
    let forged = json!({
        "version": 1,
        "auth": "other",
        "event": "UserPromptSubmit",
        "session_id": "s",
    });
    state.observe(serde_json::to_vec(&forged).unwrap().as_slice());
    assert_eq!(state.state(), AgentState::Idle);
}

#[test]
fn stop_without_a_prompt_or_session_start_proves_no_saved_history() {
    let mut fresh = started("s");
    fresh.observe(&record(
        "Stop",
        "s",
        json!({"background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(fresh.state(), AgentState::Unknown);
    assert_eq!(fresh.resume_target(), None);

    let mut orphan = state();
    orphan.observe(&record(
        "Stop",
        "s",
        json!({"background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(orphan.state(), AgentState::Unknown);
    assert_eq!(orphan.resume_target(), None);
}

#[test]
fn clear_after_a_completed_turn_never_restores_history_from_a_spurious_stop() {
    let mut state = completed("s");
    state.observe(&record("SessionEnd", "s", json!({"reason": "clear"})));
    state.observe(&record("SessionStart", "s", json!({"source": "clear"})));
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);
    state.observe(&record(
        "Stop",
        "s",
        json!({"background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn resume_switch_marks_the_new_identity_idle() {
    let mut state = completed("old");
    state.observe(&record("SessionEnd", "old", json!({"reason": "resume"})));
    state.observe(&record("SessionStart", "new", json!({"source": "resume"})));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(state.resume_identity(), Some("new"));
    assert_eq!(state.resume_target().unwrap().cwd, PathBuf::from("/work"));
}

#[test]
fn relay_reduces_payloads_and_drops_subagent_context() {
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
fn direct_commands_pass_through_while_option_values_stay_supervised() {
    for values in [
        vec!["-p", "x"],
        vec!["--version"],
        vec!["mcp", "list"],
        vec!["agents"],
        vec!["--model", "sonnet", "agents"],
    ] {
        assert!(
            Launch::parse(&args(&values), true).unwrap().passthrough,
            "{values:?}"
        );
    }
    for values in [
        vec!["--model", "agents"],
        vec!["fix", "agents"],
        vec!["--model", "sonnet"],
        vec!["--add-dir", "a", "mcp"],
    ] {
        assert!(
            !Launch::parse(&args(&values), true).unwrap().passthrough,
            "{values:?}"
        );
    }
    assert!(
        Launch::parse(&args(&["--model", "sonnet"]), false)
            .unwrap()
            .passthrough
    );
}

#[test]
fn resume_replays_only_persistent_options() {
    let launch = Launch::parse(
        &args(&[
            "--model",
            "sonnet",
            "--resume",
            "abc",
            "-c",
            "prompt",
            "--add-dir",
            "a",
            "b",
        ]),
        true,
    )
    .unwrap();
    assert_eq!(
        launch.persistent,
        args(&["--model", "sonnet", "--add-dir", "a", "b"])
    );
    assert!(launch.replayable);
    assert!(!launch.has_settings);
}

#[test]
fn channel_options_consume_every_server() {
    let launch = Launch::parse(
        &args(&["--channels", "server:a", "server:b", "agents"]),
        true,
    )
    .unwrap();
    assert!(!launch.passthrough);
    assert!(!launch.replayable);
    assert_eq!(
        launch.persistent,
        args(&["--channels", "server:a", "server:b", "agents"])
    );
}

#[test]
fn inline_variadic_options_never_swallow_the_prompt() {
    let inline = Launch::parse(&args(&["--allowed-tools=Bash", "fix the bug"]), true).unwrap();
    assert_eq!(inline.persistent, args(&["--allowed-tools=Bash"]));
    assert!(inline.replayable);

    // Without an inline value the option owns every following token.
    let separate = Launch::parse(&args(&["--add-dir", "/x", "fix the bug"]), true).unwrap();
    assert_eq!(
        separate.persistent,
        args(&["--add-dir", "/x", "fix the bug"])
    );
}

#[test]
fn ambiguous_or_unreproducible_options_disable_hibernation() {
    for values in [
        vec!["-w", "x"],
        vec!["--worktree", "x"],
        vec!["--environment", "ccpool_x"],
        vec!["--environment=ccpool_x"],
        vec!["--rc"],
        vec!["--remote-control"],
        vec!["--dangerously-load-development-channels", "server:x"],
        vec!["--flag", "value"],
        vec!["-z"],
    ] {
        assert!(
            !Launch::parse(&args(&values), true).unwrap().replayable,
            "{values:?}"
        );
    }
    assert!(Launch::parse(&args(&["--flag"]), true).unwrap().replayable);
}

#[test]
fn separator_stops_parsing_and_settings_are_detected_in_both_forms() {
    let launch = Launch::parse(&args(&["--model", "sonnet", "--", "--resume", "x"]), true).unwrap();
    assert_eq!(launch.persistent, args(&["--model", "sonnet"]));
    assert!(launch.replayable);
    assert!(!launch.has_settings);

    assert!(
        Launch::parse(&args(&["--settings=x"]), true)
            .unwrap()
            .has_settings
    );
    assert!(
        Launch::parse(&args(&["--settings", "x"]), true)
            .unwrap()
            .has_settings
    );
}

fn test_runtime(replayable: bool) -> (ClaudeRuntime, UnixDatagram) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("hook.sock");
    let socket = UnixDatagram::bind(&path).unwrap();
    socket.set_nonblocking(true).unwrap();
    let runtime = ClaudeRuntime::new(
        directory,
        socket,
        "secret".into(),
        PathBuf::from("/work"),
        args(&["--model", "sonnet"]),
        replayable,
    );
    (runtime, UnixDatagram::unbound().unwrap())
}

fn send(runtime: &ClaudeRuntime, peer: &UnixDatagram, datagram: &[u8]) {
    let path = runtime.socket.local_addr().unwrap();
    peer.send_to(datagram, path.as_pathname().unwrap()).unwrap();
}

fn idle_runtime(transcript: Option<&Path>, replayable: bool) -> (ClaudeRuntime, UnixDatagram) {
    let (mut runtime, peer) = test_runtime(replayable);
    send(
        &runtime,
        &peer,
        &record(
            "SessionStart",
            "s",
            json!({
                "source": "startup",
                "transcript_path": transcript.map(|path| path.to_string_lossy().into_owned()),
            }),
        ),
    );
    send(
        &runtime,
        &peer,
        &record("UserPromptSubmit", "s", json!({"prompt_id": "p1"})),
    );
    send(
        &runtime,
        &peer,
        &record(
            "Stop",
            "s",
            json!({"prompt_id": "p1", "background_tasks": 0, "session_crons": 0}),
        ),
    );
    runtime.pump(&[libc::POLLIN]).unwrap();
    assert_eq!(runtime.state(), AgentState::Idle);
    (runtime, peer)
}

#[test]
fn pump_folds_datagrams_into_idle_state() {
    let (runtime, _peer) = idle_runtime(None, true);
    assert_eq!(runtime.resume_identity(), Some("s"));
}

#[test]
fn a_cross_worktree_resume_finds_the_transcript_by_session() {
    let config = tempfile::tempdir().unwrap();
    let projects = config.path().join("projects");
    let original = projects.join("-media-elsewhere-worktree");
    std::fs::create_dir_all(&original).unwrap();
    let transcript = original.join("s.jsonl");
    std::fs::write(&transcript, b"{}\n").unwrap();

    assert_eq!(
        locate_transcript(config.path(), "s").as_deref(),
        Some(transcript.as_path())
    );
    assert_eq!(locate_transcript(config.path(), "unknown"), None);
}

#[test]
fn shutdown_waits_for_an_old_non_empty_transcript() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("s.jsonl");
    std::fs::write(&path, b"{\"type\":\"assistant\"}\n").unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(60))
        .unwrap();

    let (mut missing, _) = idle_runtime(None, true);
    assert_eq!(missing.request_shutdown().unwrap(), ShutdownAction::Noop);

    let absent_path = directory.path().join("absent.jsonl");
    let (mut absent, _) = idle_runtime(Some(&absent_path), true);
    assert_eq!(absent.request_shutdown().unwrap(), ShutdownAction::Noop);

    let empty_path = directory.path().join("empty.jsonl");
    File::create(&empty_path).unwrap();
    let (mut empty, _) = idle_runtime(Some(&empty_path), true);
    assert_eq!(empty.request_shutdown().unwrap(), ShutdownAction::Noop);

    let fresh_path = directory.path().join("fresh.jsonl");
    std::fs::write(&fresh_path, b"{}\n").unwrap();
    File::options()
        .write(true)
        .open(&fresh_path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(1))
        .unwrap();
    let (mut fresh, _) = idle_runtime(Some(&fresh_path), true);
    assert_eq!(fresh.request_shutdown().unwrap(), ShutdownAction::Noop);

    let (mut ready, _) = idle_runtime(Some(&path), true);
    assert_eq!(
        ready.request_shutdown().unwrap(),
        ShutdownAction::SendPty(b"\x03")
    );
    assert_eq!(
        ready.request_shutdown().unwrap(),
        ShutdownAction::WaitForChild
    );
    ready.cancel_shutdown().unwrap();
    assert!(!ready.shutdown_pending());

    let (mut disabled, _) = idle_runtime(Some(&path), false);
    assert_eq!(disabled.request_shutdown().unwrap(), ShutdownAction::Noop);
}

#[test]
fn resume_args_carry_the_exact_session_and_original_options() {
    let (runtime, _peer) = idle_runtime(None, true);
    assert_eq!(
        runtime.resume_args().unwrap(),
        args(&["--resume", "s", "--model", "sonnet"])
    );
    let (disabled, _peer) = idle_runtime(None, false);
    assert!(disabled.resume_args().is_err());
    let (mut orphan, _peer) = test_runtime(false);
    assert!(orphan.resume_args().is_err());
    assert_eq!(orphan.request_shutdown().unwrap(), ShutdownAction::Noop);
}

#[test]
fn interrupt_exit_accepts_only_the_conventional_ctrl_c_code() {
    use std::os::unix::process::ExitStatusExt;
    let (runtime, _peer) = test_runtime(true);
    assert!(runtime.accepts_interrupt_exit(&std::process::ExitStatus::from_raw(130 << 8)));
    assert!(!runtime.accepts_interrupt_exit(&std::process::ExitStatus::from_raw(0)));
    assert!(!runtime.accepts_interrupt_exit(&std::process::ExitStatus::from_raw(1 << 8)));
    assert!(!runtime.accepts_interrupt_exit(&std::process::ExitStatus::from_raw(libc::SIGINT)));
}

#[test]
fn hook_command_quotes_and_strips_only_a_replaced_path() {
    assert_eq!(quote_exe("/tmp/pisolino"), "'/tmp/pisolino' __claude-hook");
    assert_eq!(quote_exe("/tmp/it's"), "'/tmp/it'\\''s' __claude-hook");

    assert_eq!(relay_path("/tmp/pisolino"), ("/tmp/pisolino", false));

    let directory = tempfile::tempdir().unwrap();
    let deleted_name = directory.path().join("pisolino (deleted)");
    std::fs::write(&deleted_name, b"").unwrap();
    let deleted_text = deleted_name.to_string_lossy().into_owned();
    assert_eq!(relay_path(&deleted_text), (deleted_text.as_str(), true));

    let replaced = directory.path().join("pisolino");
    std::fs::write(&replaced, b"").unwrap();
    let replaced_text = replaced.to_string_lossy().into_owned();
    let with_suffix = format!("{replaced_text} (deleted)");
    assert_eq!(relay_path(&with_suffix), (replaced_text.as_str(), true));
}

#[test]
fn shutdown_tick_repeats_then_times_out() {
    let (mut runtime, _peer) = test_runtime(true);
    assert_eq!(runtime.shutdown_tick().unwrap(), None);
    runtime.shutdown_started = Some(Instant::now() - SHUTDOWN_TIMEOUT - Duration::from_secs(1));
    assert!(runtime.shutdown_tick().is_err());
    runtime.shutdown_started = Some(Instant::now());
    runtime.next_shutdown = Instant::now() - Duration::from_millis(1);
    assert_eq!(runtime.shutdown_tick().unwrap(), Some(&b"\x03"[..]));
    assert_eq!(runtime.shutdown_tick().unwrap(), None);
}
