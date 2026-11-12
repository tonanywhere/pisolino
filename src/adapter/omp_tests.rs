use super::*;
use crate::adapter::{AgentRuntime, AgentState, ShutdownStatus};
use serde_json::Value;
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    os::unix::ffi::OsStringExt,
    time::{Duration, Instant},
};

fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(|value| OsString::from(*value)).collect()
}

#[test]
fn initial_arguments_are_exact_bytes_and_resume_drops_one_shot_input() {
    let original = vec![
        OsString::from("--model=opus"),
        OsString::from("--resume"),
        OsString::from("old-session"),
        OsString::from_vec(vec![0xff]),
        OsString::from("initial prompt"),
        OsString::from("--extension=user-extension.ts"),
        OsString::from("--cwd"),
        OsString::from("/tmp/original"),
    ];
    let launch = Launch::parse(&original, true).unwrap();
    assert_eq!(launch.initial, original);
    assert_eq!(
        launch.persistent,
        args(&["--model=opus", "--extension=user-extension.ts",]),
    );

    let (mut runtime, _peer) = test_runtime();
    runtime.persistent = launch.persistent.clone();
    runtime.replayable = launch.replayable;
    let mut record = snapshot(
        1,
        "exact-session-id",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    );
    record.cwd = Some("/tmp/actual".into());
    runtime.observe_test(record);
    assert_eq!(
        runtime.resume_args().unwrap(),
        args(&[
            "--resume",
            "exact-session-id",
            "--model=opus",
            "--extension=user-extension.ts",
            "--cwd",
            "/tmp/actual",
        ])
    );
}

#[test]
fn actual_omp_direct_launches_are_classified_without_promoting_option_values() {
    for values in [
        vec!["-p", "prompt"],
        vec!["--print=true", "prompt"],
        vec!["--mode", "text"],
        vec!["--mode", "json"],
        vec!["--mode", "rpc"],
        vec!["--mode", "acp"],
        vec!["--mode", "rpc-ui"],
        vec!["--mode=rpc"],
        vec!["--help"],
        vec!["-v"],
        vec!["auth"],
        vec!["acp"],
    ] {
        assert!(Launch::parse(&args(&values), true).unwrap().passthrough);
    }
    for values in [
        vec!["--model", "auth"],
        vec!["--extension", "auth", "prompt"],
        vec!["--unknown-extension", "auth", "prompt"],
    ] {
        assert!(!Launch::parse(&args(&values), true).unwrap().passthrough);
    }
    assert!(
        !Launch::parse(&args(&["launch", "prompt"]), true)
            .unwrap()
            .passthrough
    );
    assert!(
        !Launch::parse(&args(&["--", "--help"]), true)
            .unwrap()
            .passthrough
    );
    assert!(
        Launch::parse(&args(&["anything"]), false)
            .unwrap()
            .passthrough
    );
}

#[test]
fn every_registered_management_command_bypasses_supervision() {
    for command in MANAGEMENT_COMMANDS {
        assert!(
            Launch::parse(&args(&[command]), true).unwrap().passthrough,
            "{command}"
        );
    }
}
#[test]
fn selectors_and_bare_picker_are_not_replayed() {
    for values in [
        vec!["--resume", "session"],
        vec!["-r", "session"],
        vec!["--resume"],
        vec!["--continue", "prompt"],
        vec!["--restore", "session"],
        vec!["--session=session", "prompt"],
    ] {
        let launch = Launch::parse(&args(&values), true).unwrap();
        assert!(!launch.passthrough);
        let (mut runtime, _peer) = test_runtime();
        runtime.persistent = launch.persistent.clone();
        runtime.replayable = launch.replayable;
        runtime.observe_test(snapshot(
            1,
            "new",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert_eq!(
            runtime.resume_args().unwrap(),
            args(&["--resume", "new", "--cwd", "/tmp"])
        );
    }
}

#[test]
fn known_valueless_options_do_not_consume_prompts_attachments_or_commands() {
    let launch = Launch::parse(
        &args(&["--no-extensions", "--no-tools", "initial prompt"]),
        true,
    )
    .unwrap();
    assert_eq!(launch.persistent, args(&["--no-extensions", "--no-tools"]));
    let (mut runtime, _peer) = test_runtime();
    runtime.persistent = launch.persistent.clone();
    runtime.replayable = launch.replayable;
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(
        runtime.resume_args().unwrap(),
        args(&[
            "--resume",
            "session",
            "--no-extensions",
            "--no-tools",
            "--cwd",
            "/tmp"
        ])
    );

    let attachment = Launch::parse(
        &args(&["--no-extensions", "--no-tools", "@small.txt", "question"]),
        true,
    )
    .unwrap();
    assert_eq!(
        attachment.persistent,
        args(&["--no-extensions", "--no-tools"])
    );
    assert!(
        Launch::parse(&args(&["--no-title", "models"]), true)
            .unwrap()
            .passthrough
    );
}

#[test]
fn ambiguous_long_options_disable_hibernation_before_prepare() {
    let unknown = Launch::parse(&args(&["--custom-boolean", "initial prompt"]), true).unwrap();
    assert!(!unknown.replayable);

    let extension_shadow = Launch::parse(
        &args(&["--extension", "/tmp/user.ts", "--plan", "initial prompt"]),
        true,
    )
    .unwrap();
    assert!(!extension_shadow.replayable);
    assert_eq!(extension_shadow.persistent, args(&[]));

    let (mut runtime, _peer) = test_runtime();
    runtime.persistent = unknown.persistent.clone();
    runtime.replayable = unknown.replayable;
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert!(runtime.resume_args().is_err());
    assert!(!runtime.request_shutdown().unwrap());
}

#[test]
fn extension_shadowed_arities_disable_hibernation_for_trusted_and_discovered_extensions() {
    for values in [
        vec![
            "--trusted-extension",
            "/tmp/user.ts",
            "--plan",
            "initial prompt",
        ],
        vec![
            "--trusted-extension",
            "/tmp/user.ts",
            "--model",
            "initial prompt",
        ],
        vec![
            "--trusted-extension",
            "/tmp/user.ts",
            "--no-tools",
            "initial prompt",
        ],
        vec!["--plan", "initial prompt"],
        vec!["--model", "initial prompt"],
        vec!["--no-tools", "initial prompt"],
    ] {
        let launch = Launch::parse(&args(&values), true).unwrap();
        assert_eq!(launch.initial, args(&values));
        assert!(!launch.replayable, "{values:?}");
        assert!(
            launch
                .persistent
                .iter()
                .all(|arg| arg != &OsString::from("initial prompt")),
            "{values:?}"
        );
        let (mut runtime, _peer) = test_runtime();
        runtime.persistent = launch.persistent.clone();
        runtime.replayable = launch.replayable;
        runtime.observe_test(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert!(runtime.resume_args().is_err(), "{values:?}");
    }
}

#[test]
fn extension_loader_values_are_not_replayed_or_prepared_when_shadowable() {
    for loader in ["--hook", "--extension", "--trusted-extension"] {
        let initial = args(&[loader, "/tmp/user.ts", "initial prompt"]);
        let launch = Launch::parse(&initial, true).unwrap();
        assert_eq!(launch.initial, initial);
        assert!(!launch.replayable, "{loader}");
        assert!(launch.persistent.is_empty(), "{loader}");

        let (mut runtime, _peer) = test_runtime();
        runtime.persistent = launch.persistent.clone();
        runtime.replayable = launch.replayable;
        runtime.observe_test(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert!(runtime.resume_args().is_err());
        assert!(!runtime.request_shutdown().unwrap());
        assert_eq!(runtime.shutdown_status(), ShutdownStatus::Inactive);
    }
    for loader in [
        "--hook=/tmp/user.ts",
        "--extension=/tmp/user.ts",
        "--trusted-extension=/tmp/user.ts",
    ] {
        let launch = Launch::parse(&args(&[loader, "initial prompt"]), true).unwrap();
        assert!(launch.replayable, "{loader}");
        assert_eq!(launch.persistent, args(&[loader]));
    }
}

#[test]
fn trusted_extension_mode_rejects_upstream_forbidden_mixing() {
    assert_eq!(
        Launch::parse(&args(&["--trusted-extension", "/tmp/user.ts"]), true)
            .unwrap()
            .extension_flag(),
        "--trusted-extension"
    );
    assert_eq!(
        Launch::parse(&args(&["--extension", "/tmp/user.ts"]), true)
            .unwrap()
            .extension_flag(),
        "--extension"
    );
    assert!(Launch::parse(
        &args(&[
            "--trusted-extension",
            "/tmp/trusted.ts",
            "--extension",
            "/tmp/ordinary.ts",
        ]),
        true,
    )
    .is_err());
}

#[test]
fn injected_extension_preserves_user_extensions_and_option_boundary() {
    let ordinary = Launch::parse(
        &args(&["--extension", "/tmp/user.ts", "--", "prompt"]),
        true,
    )
    .unwrap();
    assert_eq!(
        ordinary.inject_extension(&ordinary.initial, OsStr::new("/tmp/owned.ts"),),
        args(&[
            "--extension",
            "/tmp/user.ts",
            "--extension",
            "/tmp/owned.ts",
            "--",
            "prompt",
        ])
    );

    let trusted = Launch::parse(
        &args(&["--trusted-extension", "/tmp/user.ts", "prompt"]),
        true,
    )
    .unwrap();
    assert_eq!(
        trusted.inject_extension(&trusted.initial, OsStr::new("/tmp/owned.ts")),
        args(&[
            "--trusted-extension",
            "/tmp/user.ts",
            "prompt",
            "--trusted-extension",
            "/tmp/owned.ts",
        ])
    );
}

#[test]
fn separator_keeps_flag_shaped_prompt_out_of_classification_and_resume() {
    let launch = Launch::parse(&args(&["--model=opus", "--", "--print", "prompt"]), true).unwrap();
    assert!(!launch.passthrough);
    assert_eq!(launch.persistent, args(&["--model=opus"]));
}

#[test]
fn omp_state_requires_saved_history_before_idle() {
    let mut state = OmpState::new("secret".into());
    state.observe(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(false),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(!state.shutdown_eligible());

    state.observe(snapshot(
        2,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(
        state
            .resume_target()
            .map(|target| target.session_id.as_str()),
        Some("session")
    );
}

#[test]
fn omp_state_treats_each_busy_observation_as_busy() {
    for (busy, running_jobs, running_subagents) in [
        (Some(true), Some(0), Some(0)),
        (Some(false), Some(1), Some(0)),
        (Some(false), Some(0), Some(1)),
    ] {
        let mut state = OmpState::new("secret".into());
        state.observe(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            busy,
            Some(0),
            running_jobs,
            running_subagents,
            Some(0),
        ));
        assert_eq!(state.state(), AgentState::Busy);
        assert!(!state.shutdown_eligible());
    }
}

#[test]
fn pending_delivery_keeps_completed_jobs_busy() {
    let mut state = OmpState::new("secret".into());
    state.observe(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(1),
    ));
    assert_eq!(state.state(), AgentState::Busy);
}

#[test]
fn switching_identity_revokes_the_old_resume_target_until_reconfirmed() {
    let mut state = OmpState::new("secret".into());
    state.observe(snapshot(
        1,
        "old",
        Some("/tmp/old.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(state.state(), AgentState::Idle);

    state.observe(snapshot(
        2,
        "new",
        Some("/tmp/new.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    state.observe(snapshot(
        3,
        "new",
        Some("/tmp/new.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(
        state
            .resume_target()
            .map(|target| target.session_id.as_str()),
        Some("new")
    );
}

#[test]
fn invalid_records_revoke_idle_eligibility() {
    let mut state = OmpState::new("secret".into());
    state.observe(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(state.state(), AgentState::Idle);

    let mut unsupported = snapshot(
        2,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    );
    unsupported.version = Some(2);
    state.observe(unsupported);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    let mut missing = snapshot(
        3,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    );
    missing.session_id = None;
    state.observe(missing);
    assert_eq!(state.state(), AgentState::Unknown);

    state.disconnect();
    assert_eq!(state.state(), AgentState::Unknown);
}

#[test]
fn decoder_accepts_partial_and_multiple_lines_but_bounds_each_record() {
    let first = wire_snapshot(&snapshot(
        1,
        "one",
        Some("/tmp/one.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    let second = wire_snapshot(&snapshot(
        2,
        "two",
        Some("/tmp/two.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    let mut decoder = OmpDecoder::new();
    let split = first.len() / 2;
    assert!(decoder.push(&first[..split]).unwrap().is_empty());
    let mut remainder = first[split..].to_vec();
    remainder.push(b'\n');
    remainder.extend_from_slice(&second);
    remainder.push(b'\n');
    let records = decoder.push(&remainder).unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].seq, Some(1));
    assert_eq!(records[1].seq, Some(2));

    let oversized = vec![b'x'; MAX_RECORD_BYTES + 1];
    assert!(decoder.push(&oversized).is_err());
}

#[test]
fn runtime_fails_closed_on_malformed_control_eof_and_oversized_records() {
    for payload in [b"not-json\n".to_vec(), {
        let mut oversized = vec![b'x'; MAX_RECORD_BYTES + 1];
        oversized.push(b'\n');
        oversized
    }] {
        let (mut runtime, mut peer) = test_runtime();
        runtime.set_child_pid(std::process::id());
        runtime.pump(&[]).unwrap();
        peer.write_all(&payload).unwrap();
        runtime.pump(&[]).unwrap();
        assert!(runtime.disconnected());
        assert_eq!(runtime.state(), AgentState::Unknown);
        assert_eq!(runtime.shutdown_status(), ShutdownStatus::Inactive);
    }

    let (mut runtime, peer) = test_runtime();
    runtime.set_child_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    peer.shutdown(std::net::Shutdown::Write).unwrap();
    runtime.pump(&[]).unwrap();
    assert!(runtime.disconnected());
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert!(!runtime.disconnect_timed_out());
}

#[test]
fn orderly_control_eof_retains_confirmed_target_without_idle_eligibility() {
    let (mut runtime, peer) = test_runtime();
    runtime.set_child_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(runtime.state(), AgentState::Idle);

    peer.shutdown(std::net::Shutdown::Write).unwrap();
    runtime.pump(&[]).unwrap();

    assert_eq!(runtime.state(), AgentState::Unknown);
    assert_eq!(
        runtime
            .resume_target()
            .map(|target| target.session_id.as_str()),
        Some("session")
    );
    assert_eq!(
        runtime.resume_args().unwrap(),
        args(&["--resume", "session", "--cwd", "/tmp"])
    );
    assert!(!runtime.request_shutdown().unwrap());
}

#[test]
fn truncated_control_record_revokes_confirmed_target() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_child_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert!(runtime.resume_target().is_some());

    peer.write_all(b"{\"type\":\"snapshot\"").unwrap();
    peer.shutdown(std::net::Shutdown::Write).unwrap();
    runtime.pump(&[]).unwrap();

    assert_eq!(runtime.state(), AgentState::Unknown);
    assert!(runtime.resume_target().is_none());
    assert!(runtime.resume_args().is_err());
}

#[test]
fn malformed_control_record_revokes_confirmed_target() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_child_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert!(runtime.resume_target().is_some());

    peer.write_all(b"not-json\n").unwrap();
    runtime.pump(&[]).unwrap();

    assert_eq!(runtime.state(), AgentState::Unknown);
    assert!(runtime.resume_target().is_none());
    assert!(runtime.resume_args().is_err());
}

#[test]
fn missing_or_non_string_record_type_revokes_confirmed_target_before_eof() {
    for payload in ["{}\n", "{\"type\":null}\n", "{\"type\":1}\n"] {
        let (mut runtime, mut peer) = test_runtime();
        runtime.set_child_pid(std::process::id());
        runtime.pump(&[]).unwrap();
        runtime.observe_test(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert_eq!(runtime.state(), AgentState::Idle);

        peer.write_all(payload.as_bytes()).unwrap();
        peer.shutdown(std::net::Shutdown::Write).unwrap();
        runtime.pump(&[]).unwrap();

        assert_eq!(runtime.state(), AgentState::Unknown);
        assert!(runtime.resume_target().is_none());
        assert!(runtime.resume_args().is_err());
    }
}

fn wire_snapshot(record: &OmpRecord) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "version": record.version,
        "type": record.record_type.as_deref(),
        "request_id": record.request_id.as_deref(),
        "seq": record.seq,
        "auth": record.auth.as_deref(),
        "session_id": record.session_id.as_deref(),
        "session_file": record.session_file.as_deref(),
        "cwd": record.cwd.as_deref(),
        "saved_history": record.saved_history,
        "busy": record.busy,
        "queued_messages": record.queued_messages,
        "running_jobs": record.running_jobs,
        "running_subagents": record.running_subagents,
        "pending_deliveries": record.pending_deliveries,
    }))
    .unwrap()
}

#[allow(clippy::too_many_arguments)]
fn snapshot(
    seq: u64,
    session_id: &str,
    session_file: Option<&str>,
    saved_history: Option<bool>,
    busy: Option<bool>,
    queued_messages: Option<u64>,
    running_jobs: Option<u64>,
    running_subagents: Option<u64>,
    pending_deliveries: Option<u64>,
) -> OmpRecord {
    OmpRecord {
        version: Some(1),
        record_type: Some("snapshot".into()),
        request_id: None,
        seq: Some(seq),
        auth: Some("secret".into()),
        session_id: Some(session_id.into()),
        session_file: session_file.map(str::to_owned),
        cwd: Some("/tmp".into()),
        saved_history,
        busy,
        queued_messages,
        running_jobs,
        running_subagents,
        pending_deliveries,
    }
}

#[test]
fn prepared_shutdown_for_old_identity_cannot_commit_after_switch() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_child_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session-a",
        Some("/tmp/a.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert!(runtime.request_shutdown().unwrap());
    runtime.pump(&[]).unwrap();
    let prepare = read_line(&mut peer);
    let request_id = serde_json::from_str::<Value>(&prepare).unwrap()["request_id"]
        .as_str()
        .unwrap()
        .to_owned();
    peer.write_all(
        serde_json::to_string(&serde_json::json!({
            "version": 1,
            "type": "ready",
            "request_id": request_id,
            "session_id": "session-a",
            "session_file": "/tmp/a.jsonl",
            "cwd": "/tmp",
            "seq": 1,
            "auth": "secret",
        }))
        .unwrap()
        .as_bytes(),
    )
    .unwrap();
    peer.write_all(b"\n").unwrap();
    runtime.pump(&[]).unwrap();
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::Preparing);
    runtime.observe_test(snapshot(
        2,
        "session-b",
        Some("/tmp/b.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::Inactive);
    runtime.shutdown_poll(true).unwrap();
    runtime.pump(&[]).unwrap();
    let cancel = read_line(&mut peer);
    assert_eq!(
        serde_json::from_str::<Value>(&cancel).unwrap()["type"],
        "cancel_shutdown"
    );
    assert_no_record(&mut peer);
}

#[test]
fn partial_control_records_are_buffered_without_authorizing_stale_ack() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_child_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert!(runtime.request_shutdown().unwrap());
    runtime.pump(&[]).unwrap();
    let prepare = read_line(&mut peer);
    let request_id = serde_json::from_str::<Value>(&prepare).unwrap()["request_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let ready = serde_json::to_vec(&serde_json::json!({
        "version": 1,
        "type": "ready",
        "request_id": request_id,
        "session_id": "session",
        "session_file": "/tmp/session.jsonl",
        "cwd": "/tmp",
        "seq": 1,
        "auth": "secret",
    }))
    .unwrap();
    for chunk in ready.chunks(3) {
        peer.write_all(chunk).unwrap();
        runtime.pump(&[]).unwrap();
    }
    runtime.shutdown_poll(true).unwrap();
    runtime.pump(&[]).unwrap();
    assert_no_record(&mut peer);
    peer.write_all(b"\n").unwrap();
    runtime.pump(&[]).unwrap();
    runtime.shutdown_poll(true).unwrap();
    runtime.pump(&[]).unwrap();
    let commit = read_line(&mut peer);
    assert_eq!(
        serde_json::from_str::<Value>(&commit).unwrap()["type"],
        "commit_shutdown"
    );
}

#[test]
fn busy_transition_cancels_ready_shutdown_and_stale_acceptance() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_child_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert!(runtime.request_shutdown().unwrap());
    runtime.pump(&[]).unwrap();
    let prepare = read_line(&mut peer);
    let request_id = serde_json::from_str::<Value>(&prepare).unwrap()["request_id"]
        .as_str()
        .unwrap()
        .to_owned();
    peer.write_all(
        serde_json::to_string(&serde_json::json!({
            "version": 1,
            "type": "ready",
            "request_id": request_id,
            "session_id": "session",
            "session_file": "/tmp/session.jsonl",
            "cwd": "/tmp",
            "seq": 1,
            "auth": "secret",
        }))
        .unwrap()
        .as_bytes(),
    )
    .unwrap();
    peer.write_all(b"\n").unwrap();
    runtime.pump(&[]).unwrap();
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::Preparing);
    runtime.observe_test(snapshot(
        2,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(true),
        Some(0),
        Some(1),
        Some(0),
        Some(0),
    ));
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::Inactive);
    runtime.shutdown_poll(true).unwrap();
    runtime.pump(&[]).unwrap();
    let cancel = read_line(&mut peer);
    assert_eq!(
        serde_json::from_str::<Value>(&cancel).unwrap()["type"],
        "cancel_shutdown"
    );
    assert_no_record(&mut peer);
    peer.write_all(
        serde_json::to_string(&serde_json::json!({
            "version": 1,
            "type": "accepted",
            "request_id": request_id,
            "session_id": "session",
            "session_file": "/tmp/session.jsonl",
            "cwd": "/tmp",
            "seq": 1,
            "auth": "secret",
        }))
        .unwrap()
        .as_bytes(),
    )
    .unwrap();
    peer.write_all(b"\n").unwrap();
    runtime.pump(&[]).unwrap();
    assert_ne!(runtime.shutdown_status(), ShutdownStatus::Accepted);
}

#[test]
fn accepted_shutdown_can_be_revoked_by_matching_rejection() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_child_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert!(runtime.request_shutdown().unwrap());
    runtime.pump(&[]).unwrap();
    let prepare = read_line(&mut peer);
    let request_id = serde_json::from_str::<Value>(&prepare).unwrap()["request_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let ready = serde_json::json!({
        "version": 1,
        "type": "ready",
        "request_id": request_id,
        "session_id": "session",
        "session_file": "/tmp/session.jsonl",
        "cwd": "/tmp",
        "seq": 1,
        "auth": "secret",
    });
    peer.write_all(format!("{ready}\n").as_bytes()).unwrap();
    runtime.pump(&[]).unwrap();
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::Preparing);
    runtime.shutdown_poll(true).unwrap();
    runtime.pump(&[]).unwrap();
    let commit = read_line(&mut peer);
    let commit_request = serde_json::from_str::<Value>(&commit).unwrap();
    let accepted = serde_json::json!({
        "version": 1,
        "type": "accepted",
        "request_id": request_id,
        "session_id": "session",
        "session_file": "/tmp/session.jsonl",
        "cwd": "/tmp",
        "seq": 1,
        "auth": "secret",
    });
    let rejected = serde_json::json!({
        "version": 1,
        "type": "rejected",
        "request_id": commit_request["request_id"],
        "session_id": "session",
        "session_file": "/tmp/session.jsonl",
        "cwd": "/tmp",
        "seq": 1,
        "auth": "secret",
    });
    peer.write_all(format!("{accepted}\n{rejected}\n").as_bytes())
        .unwrap();
    runtime.pump(&[]).unwrap();
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::Inactive);
    assert!(!runtime.disconnected());
}

#[test]
fn accepted_shutdown_times_out_without_child_exit() {
    let (mut runtime, _peer) = test_runtime();
    runtime.accepted = true;
    runtime.accepted_at = Some(Instant::now() - SHUTDOWN_TIMEOUT);
    assert!(runtime.shutdown_poll(true).is_err());
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::Requested);
    assert!(runtime.disconnected());
}

#[test]
fn ready_request_commits_only_when_quiescent() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_child_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert!(runtime.request_shutdown().unwrap());
    runtime.pump(&[]).unwrap();
    let prepare = read_line(&mut peer);
    let request_id = serde_json::from_str::<Value>(&prepare).unwrap()["request_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let ready = serde_json::json!({
        "version": 1,
        "type": "ready",
        "request_id": request_id,
        "session_id": "session",
        "session_file": "/tmp/session.jsonl",
        "cwd": "/tmp",
        "seq": 1,
        "auth": "secret",
    });
    peer.write_all(format!("{ready}\n").as_bytes()).unwrap();
    runtime.pump(&[]).unwrap();

    runtime.shutdown_poll(false).unwrap();
    runtime.pump(&[]).unwrap();
    assert_no_record(&mut peer);

    runtime.shutdown_poll(true).unwrap();
    runtime.pump(&[]).unwrap();
    let commit = read_line(&mut peer);
    assert_eq!(
        serde_json::from_str::<Value>(&commit).unwrap()["type"],
        "commit_shutdown"
    );
}

#[test]
fn accepted_then_connection_failure_reports_requested() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_child_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert!(runtime.request_shutdown().unwrap());
    runtime.pump(&[]).unwrap();
    let prepare = read_line(&mut peer);
    let request_id = serde_json::from_str::<Value>(&prepare).unwrap()["request_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let reply = |kind: &str| {
        let record = serde_json::json!({
            "version": 1,
            "type": kind,
            "request_id": request_id,
            "session_id": "session",
            "session_file": "/tmp/session.jsonl",
            "cwd": "/tmp",
            "seq": 1,
            "auth": "secret",
        });
        format!("{record}\n")
    };
    peer.write_all(reply("ready").as_bytes()).unwrap();
    runtime.pump(&[]).unwrap();
    runtime.shutdown_poll(true).unwrap();
    runtime.pump(&[]).unwrap();
    read_line(&mut peer);
    peer.write_all(reply("accepted").as_bytes()).unwrap();
    runtime.pump(&[]).unwrap();
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::Accepted);

    peer.write_all(b"not-json\n").unwrap();
    runtime.pump(&[]).unwrap();
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::Requested);
    runtime.cancel_shutdown();
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::Inactive);
}

fn test_runtime() -> (OmpRuntime, std::os::unix::net::UnixStream) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("control.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    listener.set_nonblocking(true).unwrap();
    let (runtime, peer) = OmpRuntime::for_test(directory, listener, path, "secret".into());
    peer.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    (runtime, peer)
}

fn read_line(stream: &mut std::os::unix::net::UnixStream) -> String {
    let mut bytes = Vec::new();
    loop {
        let mut byte = [0u8; 1];
        stream.read_exact(&mut byte).unwrap();
        bytes.push(byte[0]);
        if byte[0] == b'\n' {
            return String::from_utf8(bytes).unwrap();
        }
    }
}

fn assert_no_record(stream: &mut std::os::unix::net::UnixStream) {
    let mut byte = [0u8; 1];
    assert!(stream.read_exact(&mut byte).is_err());
}
