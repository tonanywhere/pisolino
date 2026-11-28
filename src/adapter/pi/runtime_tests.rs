use super::*;
use crate::adapter::{
    pi::{
        launch::Launch,
        tests::{args, assert_no_record, read_line, snapshot, test_runtime, wire_snapshot},
    },
    AgentRuntime, AgentState, ShutdownStatus,
};
use serde_json::Value;
use std::{
    ffi::OsString,
    io::{Read, Write},
    os::unix::ffi::OsStringExt,
    time::Instant,
};

#[test]
fn resume_args_use_session_file_and_replayed_options() {
    let original = vec![
        OsString::from("--model"),
        OsString::from("opus"),
        OsString::from("--session"),
        OsString::from("old-session"),
        OsString::from_vec(vec![0xff]),
        OsString::from("initial prompt"),
        OsString::from("--extension"),
        OsString::from("user.ts"),
        OsString::from("--name"),
        OsString::from("n"),
    ];
    let launch = Launch::parse(&original, true).unwrap();
    assert_eq!(launch.initial, original);
    assert_eq!(
        launch.replayed_options,
        args(&["--model", "opus", "--extension", "user.ts"])
    );

    let (mut runtime, _peer) = test_runtime();
    runtime.replayed_options = launch.replayed_options.clone();
    runtime.replayable = launch.replayable;
    let mut record = snapshot(
        1,
        "exact-session-id",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
    );
    record.cwd = Some("/tmp/actual".into());
    runtime.observe_test(record);
    let resume = runtime.resume_args().unwrap();
    assert_eq!(
        resume,
        args(&[
            "--session",
            "/tmp/session.jsonl",
            "--model",
            "opus",
            "--extension",
            "user.ts",
        ])
    );
    assert!(!resume.iter().any(|arg| arg == "--cwd"));
}

#[test]
fn pi_selectors_and_bare_picker_are_not_replayed() {
    for values in [
        vec!["--session", "session"],
        vec!["--session-id", "id"],
        vec!["--fork", "forked"],
        vec!["--continue", "prompt"],
        vec!["--resume"],
        vec!["-r"],
        vec!["-c"],
        vec!["--name", "n"],
        vec!["-n", "x"],
    ] {
        let launch = Launch::parse(&args(&values), true).unwrap();
        assert!(!launch.unsupervised, "{values:?}");
        assert!(launch.replayed_options.is_empty(), "{values:?}");
        let (mut runtime, _peer) = test_runtime();
        runtime.replayed_options = launch.replayed_options.clone();
        runtime.replayable = launch.replayable;
        runtime.observe_test(snapshot(
            1,
            "new",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
        ));
        assert_eq!(
            runtime.resume_args().unwrap(),
            args(&["--session", "/tmp/session.jsonl"])
        );
    }
}

#[test]
fn pi_known_valueless_options_do_not_consume_prompts_or_attachments() {
    let launch = Launch::parse(
        &args(&["--no-extensions", "--no-tools", "initial prompt"]),
        true,
    )
    .unwrap();
    assert_eq!(
        launch.replayed_options,
        args(&["--no-extensions", "--no-tools"])
    );
    let (mut runtime, _peer) = test_runtime();
    runtime.replayed_options = launch.replayed_options.clone();
    runtime.replayable = launch.replayable;
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
    ));
    assert_eq!(
        runtime.resume_args().unwrap(),
        args(&[
            "--session",
            "/tmp/session.jsonl",
            "--no-extensions",
            "--no-tools",
        ])
    );

    let attachment = Launch::parse(
        &args(&["--no-extensions", "--no-tools", "@small.txt", "question"]),
        true,
    )
    .unwrap();
    assert_eq!(
        attachment.replayed_options,
        args(&["--no-extensions", "--no-tools"])
    );
}

#[test]
fn pi_ambiguous_extension_flags_disable_hibernation_before_prepare() {
    let unknown = Launch::parse(&args(&["--custom-boolean", "initial prompt"]), true).unwrap();
    assert!(!unknown.replayable);

    let (mut runtime, _peer) = test_runtime();
    runtime.replayed_options = unknown.replayed_options.clone();
    runtime.replayable = unknown.replayable;
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
    ));
    assert!(runtime.resume_args().is_err());
    assert!(!runtime.request_shutdown().unwrap());
}

#[test]
fn pi_inline_extension_flags_stay_replayable_but_separate_ones_do_not() {
    for loader in ["--preset=/tmp/user", "--extension=/tmp/user.ts"] {
        let launch = Launch::parse(&args(&[loader, "initial prompt"]), true).unwrap();
        assert!(launch.replayable, "{loader}");
        assert_eq!(launch.replayed_options, args(&[loader]));
    }
    for loader in ["--preset", "-zz"] {
        let launch = Launch::parse(&args(&[loader, "/tmp/user"]), true).unwrap();
        assert!(!launch.replayable, "{loader}");
        assert!(launch.replayed_options.is_empty(), "{loader}");

        let (mut runtime, _peer) = test_runtime();
        runtime.replayed_options = launch.replayed_options.clone();
        runtime.replayable = launch.replayable;
        runtime.observe_test(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
        ));
        assert!(runtime.resume_args().is_err());
        assert!(!runtime.request_shutdown().unwrap());
        assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
    }
}

#[test]
fn runtime_fails_closed_on_malformed_control_eof_and_oversized_records() {
    for payload in [b"not-json\n".to_vec(), {
        let mut oversized = vec![b'x'; MAX_RECORD_BYTES + 1];
        oversized.push(b'\n');
        oversized
    }] {
        let (mut runtime, mut peer) = test_runtime();
        runtime.set_client_pid(std::process::id());
        runtime.pump(&[]).unwrap();
        peer.write_all(&payload).unwrap();
        runtime.pump(&[]).unwrap();
        assert!(runtime.disconnected());
        assert_eq!(runtime.state(), AgentState::Unknown);
        assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
    }

    let (mut runtime, peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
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
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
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
        args(&["--session", "/tmp/session.jsonl"])
    );
    assert!(!runtime.request_shutdown().unwrap());
}

#[test]
fn truncated_control_record_revokes_confirmed_target() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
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
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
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
        runtime.set_client_pid(std::process::id());
        runtime.pump(&[]).unwrap();
        runtime.observe_test(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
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

#[test]
fn prepared_shutdown_for_old_identity_cannot_commit_after_switch() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session-a",
        Some("/tmp/a.jsonl"),
        Some(true),
        Some(false),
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
    ));
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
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
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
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
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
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
    ));
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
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
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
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
    peer.write_all(format!("{accepted}\n").as_bytes()).unwrap();
    runtime.pump(&[]).unwrap();
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::Accepted);
    peer.write_all(format!("{rejected}\n").as_bytes()).unwrap();
    runtime.pump(&[]).unwrap();
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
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
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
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
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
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
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
}

#[test]
fn pi_null_session_file_cannot_prepare_shutdown() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(1, "session", None, Some(true), Some(false)));
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert!(runtime.resume_args().is_err());
    assert!(!runtime.request_shutdown().unwrap());
    runtime.pump(&[]).unwrap();
    assert_no_record(&mut peer);
}

#[test]
fn pi_unconfirmed_states_never_prepare_shutdown() {
    for record in [
        snapshot(1, "session", Some("/tmp/session.jsonl"), Some(true), None),
        snapshot(1, "session", Some("/tmp/session.jsonl"), None, Some(false)),
        snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(false),
            Some(false),
        ),
        snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(true),
        ),
    ] {
        let (mut runtime, mut peer) = test_runtime();
        runtime.set_client_pid(std::process::id());
        runtime.pump(&[]).unwrap();
        runtime.observe_test(record);
        assert!(!runtime.request_shutdown().unwrap());
        assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
        assert!(!runtime.disconnected());
        runtime.pump(&[]).unwrap();
        assert_no_record(&mut peer);
    }
}

#[test]
fn pi_accept_rejects_a_foreign_peer_pid() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_client_pid(std::process::id().wrapping_add(1));
    runtime.pump(&[]).unwrap();
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert!(runtime.resume_target().is_none());
    let mut byte = [0u8; 1];
    assert_eq!(peer.read(&mut byte).unwrap(), 0);
}

#[test]
fn pi_accept_drops_connections_before_the_client_pid_is_known() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.pump(&[]).unwrap();
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert!(runtime.resume_target().is_none());
    let mut byte = [0u8; 1];
    assert_eq!(peer.read(&mut byte).unwrap(), 0);
}

#[test]
fn pi_outbound_queue_limit_fails_closed() {
    let (mut runtime, _peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
    ));
    runtime.outbound.push_back(OutboundRecord {
        bytes: vec![b'x'; CONTROL_QUEUE_LIMIT],
        offset: 0,
        record_type: "fake",
        request_id: "fake".into(),
    });
    assert!(!runtime.request_shutdown().unwrap());
    assert!(runtime.disconnected());
    assert_eq!(runtime.state(), AgentState::Unknown);
}

#[test]
fn pi_oversized_control_record_fails_closed() {
    let (mut runtime, _peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    let long_file = "x".repeat(MAX_RECORD_BYTES + 1);
    runtime.observe_test(snapshot(
        1,
        "session",
        Some(&long_file),
        Some(true),
        Some(false),
    ));
    assert!(!runtime.request_shutdown().unwrap());
    assert!(runtime.disconnected());
    assert_eq!(runtime.state(), AgentState::Unknown);
}

#[test]
fn pi_shutdown_prepare_window_cancels_through_pump() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
    ));
    assert!(runtime.request_shutdown().unwrap());
    runtime.pump(&[]).unwrap();
    read_line(&mut peer);
    runtime.pending.as_mut().unwrap().started = Instant::now() - SHUTDOWN_TIMEOUT;
    runtime.pump(&[]).unwrap();
    runtime.pump(&[]).unwrap();
    let cancel: Value = serde_json::from_str(&read_line(&mut peer)).unwrap();
    assert_eq!(cancel["type"].as_str(), Some("cancel_shutdown"));
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
}

#[test]
fn pi_shutdown_prepare_window_cancels_through_shutdown_poll() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
    ));
    assert!(runtime.request_shutdown().unwrap());
    runtime.pump(&[]).unwrap();
    read_line(&mut peer);
    runtime.pending.as_mut().unwrap().started = Instant::now() - SHUTDOWN_TIMEOUT;
    runtime.shutdown_poll(false).unwrap();
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
    runtime.pump(&[]).unwrap();
    let cancel: Value = serde_json::from_str(&read_line(&mut peer)).unwrap();
    assert_eq!(cancel["type"].as_str(), Some("cancel_shutdown"));
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
}

#[test]
fn pi_control_records_carry_the_exact_identity_and_request_id() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
    ));
    assert!(runtime.request_shutdown().unwrap());
    runtime.pump(&[]).unwrap();
    let prepare: Value = serde_json::from_str(&read_line(&mut peer)).unwrap();
    let expected_prepare = serde_json::json!({
        "version": 1,
        "type": "prepare_shutdown",
        "request_id": "pi-1",
        "session_id": "session",
        "session_file": "/tmp/session.jsonl",
        "cwd": "/tmp",
        "seq": 1,
        "auth": "secret",
    });
    assert_eq!(prepare, expected_prepare);

    let ready = serde_json::json!({
        "version": 1,
        "type": "ready",
        "request_id": "pi-1",
        "session_id": "session",
        "session_file": "/tmp/session.jsonl",
        "cwd": "/tmp",
        "seq": 1,
        "auth": "secret",
    });
    peer.write_all(format!("{ready}\n").as_bytes()).unwrap();
    runtime.pump(&[]).unwrap();
    runtime.shutdown_poll(true).unwrap();
    runtime.pump(&[]).unwrap();
    let commit: Value = serde_json::from_str(&read_line(&mut peer)).unwrap();
    let expected_commit = serde_json::json!({
        "version": 1,
        "type": "commit_shutdown",
        "request_id": "pi-1",
        "session_id": "session",
        "session_file": "/tmp/session.jsonl",
        "cwd": "/tmp",
        "seq": 1,
        "auth": "secret",
    });
    assert_eq!(commit, expected_commit);

    runtime.cancel_shutdown();
    runtime.pump(&[]).unwrap();
    let cancel: Value = serde_json::from_str(&read_line(&mut peer)).unwrap();
    assert_eq!(cancel["type"].as_str(), Some("cancel_shutdown"));
    assert!(runtime.request_shutdown().unwrap());
    runtime.pump(&[]).unwrap();
    let second: Value = serde_json::from_str(&read_line(&mut peer)).unwrap();
    let mut expected_second = expected_prepare.clone();
    expected_second["request_id"] = serde_json::json!("pi-2");
    assert_eq!(second, expected_second);
}

#[test]
fn pi_ready_requires_the_prepared_session_file() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    let mut raw = wire_snapshot(&snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
    ));
    raw.push(b'\n');
    peer.write_all(&raw).unwrap();
    runtime.pump(&[]).unwrap();
    assert_eq!(runtime.state(), AgentState::Idle);
    assert!(runtime.request_shutdown().unwrap());
    runtime.pump(&[]).unwrap();
    let prepare: Value = serde_json::from_str(&read_line(&mut peer)).unwrap();
    let request_id = prepare["request_id"].as_str().unwrap().to_owned();

    let ready = |session_file: &str| {
        serde_json::json!({
            "version": 1,
            "type": "ready",
            "request_id": request_id,
            "session_id": "session",
            "session_file": session_file,
            "cwd": "/tmp",
            "seq": 1,
            "auth": "secret",
        })
    };
    peer.write_all(format!("{}\n", ready("/tmp/moved.jsonl")).as_bytes())
        .unwrap();
    runtime.pump(&[]).unwrap();
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::Preparing);
    runtime.shutdown_poll(true).unwrap();
    runtime.pump(&[]).unwrap();
    assert_no_record(&mut peer);

    peer.write_all(format!("{}\n", ready("/tmp/session.jsonl")).as_bytes())
        .unwrap();
    runtime.pump(&[]).unwrap();
    runtime.shutdown_poll(true).unwrap();
    runtime.pump(&[]).unwrap();
    let commit: Value = serde_json::from_str(&read_line(&mut peer)).unwrap();
    assert_eq!(commit["type"].as_str(), Some("commit_shutdown"));
}

#[test]
fn pi_ready_with_wrong_token_fails_closed() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
    ));
    assert!(runtime.request_shutdown().unwrap());
    runtime.pump(&[]).unwrap();
    read_line(&mut peer);

    let ready = serde_json::json!({
        "version": 1,
        "type": "ready",
        "request_id": "pi-1",
        "session_id": "session",
        "session_file": "/tmp/session.jsonl",
        "cwd": "/tmp",
        "seq": 1,
        "auth": "wrong",
    });
    peer.write_all(format!("{ready}\n").as_bytes()).unwrap();
    runtime.pump(&[]).unwrap();
    assert!(runtime.disconnected());
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
}

#[test]
fn pi_ready_with_wrong_version_fails_closed() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
    ));
    assert!(runtime.request_shutdown().unwrap());
    runtime.pump(&[]).unwrap();
    read_line(&mut peer);

    let ready = serde_json::json!({
        "version": 2,
        "type": "ready",
        "request_id": "pi-1",
        "session_id": "session",
        "session_file": "/tmp/session.jsonl",
        "cwd": "/tmp",
        "seq": 1,
        "auth": "secret",
    });
    peer.write_all(format!("{ready}\n").as_bytes()).unwrap();
    runtime.pump(&[]).unwrap();
    assert!(runtime.disconnected());
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
}

#[test]
fn pi_accepted_with_wrong_token_fails_closed() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
    ));
    assert!(runtime.request_shutdown().unwrap());
    runtime.pump(&[]).unwrap();
    read_line(&mut peer);

    let ready = serde_json::json!({
        "version": 1,
        "type": "ready",
        "request_id": "pi-1",
        "session_id": "session",
        "session_file": "/tmp/session.jsonl",
        "cwd": "/tmp",
        "seq": 1,
        "auth": "secret",
    });
    peer.write_all(format!("{ready}\n").as_bytes()).unwrap();
    runtime.pump(&[]).unwrap();
    runtime.shutdown_poll(true).unwrap();
    runtime.pump(&[]).unwrap();
    let commit: Value = serde_json::from_str(&read_line(&mut peer)).unwrap();
    let request_id = commit["request_id"].as_str().unwrap().to_owned();

    let accepted = serde_json::json!({
        "version": 1,
        "type": "accepted",
        "request_id": request_id,
        "session_id": "session",
        "session_file": "/tmp/session.jsonl",
        "cwd": "/tmp",
        "seq": 1,
        "auth": "wrong",
    });
    peer.write_all(format!("{accepted}\n").as_bytes()).unwrap();
    runtime.pump(&[]).unwrap();
    assert!(runtime.disconnected());
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
}
