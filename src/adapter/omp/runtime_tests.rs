use super::*;
use crate::adapter::{
    omp::{
        launch::Launch,
        tests::{args, assert_no_record, read_line, snapshot, test_runtime},
    },
    AgentRuntime, AgentState, ShutdownStatus,
};
use serde_json::Value;
use std::{ffi::OsString, io::Write, os::unix::ffi::OsStringExt, time::Instant};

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
        launch.replayed_options,
        args(&["--model=opus", "--extension=user-extension.ts",]),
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
        assert!(!launch.unsupervised);
        let (mut runtime, _peer) = test_runtime();
        runtime.replayed_options = launch.replayed_options.clone();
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
        attachment.replayed_options,
        args(&["--no-extensions", "--no-tools"])
    );
    assert!(
        Launch::parse(&args(&["--no-title", "models"]), true)
            .unwrap()
            .unsupervised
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
    assert_eq!(extension_shadow.replayed_options, args(&[]));

    let (mut runtime, _peer) = test_runtime();
    runtime.replayed_options = unknown.replayed_options.clone();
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
                .replayed_options
                .iter()
                .all(|arg| arg != &OsString::from("initial prompt")),
            "{values:?}"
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
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert!(runtime.resume_args().is_err());
        assert!(!runtime.request_shutdown().unwrap());
        assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
    }
    for loader in [
        "--hook=/tmp/user.ts",
        "--extension=/tmp/user.ts",
        "--trusted-extension=/tmp/user.ts",
    ] {
        let launch = Launch::parse(&args(&[loader, "initial prompt"]), true).unwrap();
        assert!(launch.replayable, "{loader}");
        assert_eq!(launch.replayed_options, args(&[loader]));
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
    runtime.set_client_pid(std::process::id());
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
    runtime.set_client_pid(std::process::id());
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
        runtime.set_client_pid(std::process::id());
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
    runtime.set_client_pid(std::process::id());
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
    runtime.set_client_pid(std::process::id());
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
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
}
