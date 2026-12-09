use super::*;
use crate::adapter::{
    opencode::{
        launch::Launch,
        tests::{args, assert_no_record, read_line, snapshot, test_runtime},
    },
    AgentRuntime, AgentState, ShutdownStatus,
};
use serde_json::Value;
use std::{ffi::OsString, io::Write, os::unix::ffi::OsStringExt, time::Instant};

const VALID_OBSERVATION: &[u8] = b"{\"version\":1,\"major\":1,\"type\":\"snapshot\",\"seq\":1,\"auth\":\"secret\",\"session_id\":\"session\",\"cwd\":\"/tmp\",\"saved_history\":true,\"busy\":false}\n";

#[test]
fn a_valid_record_after_fail_closed_cannot_restore_state() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    let mut payload = b"{\"version\":1,\"type\":\"bogus\",\"auth\":\"secret\"}\n".to_vec();
    payload.extend_from_slice(VALID_OBSERVATION);
    peer.write_all(&payload).unwrap();
    runtime.pump(&[]).unwrap();
    assert!(runtime.disconnected());
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert!(runtime.resume_target().is_none());
}

#[test]
fn a_peer_that_is_not_the_child_is_ignored() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_client_pid(std::process::id().wrapping_add(1));
    peer.write_all(VALID_OBSERVATION).unwrap();
    runtime.pump(&[]).unwrap();
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert!(runtime.resume_target().is_none());
    assert!(!runtime.disconnected());
}

#[test]
fn a_connection_without_a_client_pid_is_ignored() {
    let (mut runtime, mut peer) = test_runtime();
    peer.write_all(VALID_OBSERVATION).unwrap();
    runtime.pump(&[]).unwrap();
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert!(runtime.resume_target().is_none());
    assert!(!runtime.disconnected());
}

#[test]
fn a_shutdown_prepare_window_cancels_hibernation() {
    let (mut runtime, _peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(1, Some("session"), Some(true), Some(false)));
    assert!(runtime.request_shutdown().unwrap());
    runtime.pending.as_mut().unwrap().started = Instant::now() - SHUTDOWN_TIMEOUT;
    runtime.pump(&[]).unwrap();
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
    assert_eq!(runtime.state(), AgentState::Unknown);
}

#[test]
fn a_ready_shutdown_times_out_inside_shutdown_poll() {
    let (mut runtime, _peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(1, Some("session"), Some(true), Some(false)));
    assert!(runtime.request_shutdown().unwrap());
    {
        let pending = runtime.pending.as_mut().unwrap();
        pending.phase = ShutdownPhase::Ready;
        pending.started = Instant::now() - SHUTDOWN_TIMEOUT;
    }
    runtime.shutdown_poll(true).unwrap();
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert!(runtime
        .outbound
        .iter()
        .all(|record| record.record_type != "commit_shutdown"));
}

#[test]
fn a_full_control_queue_fails_closed_before_prepare() {
    let (mut runtime, _peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(1, Some("session"), Some(true), Some(false)));
    runtime.outbound.push_back(OutboundRecord {
        bytes: vec![0; CONTROL_QUEUE_LIMIT],
        offset: 0,
        record_type: "blocker",
        request_id: "blocker".into(),
    });
    assert!(!runtime.request_shutdown().unwrap());
    assert!(runtime.disconnected());
    assert_eq!(runtime.state(), AgentState::Unknown);
}

#[test]
fn disconnect_window_requires_the_full_period() {
    let (mut runtime, _peer) = test_runtime();
    assert!(!runtime.disconnect_timed_out());
    runtime.lost_at = Some(Instant::now() - DISCONNECT_TIMEOUT);
    assert!(runtime.disconnect_timed_out());
}

#[test]
fn resume_args_put_cwd_then_session_then_replayed_options() {
    let (mut runtime, _peer) = test_runtime();
    runtime.replayed_options = args(&["--model", "a/b"]);
    let mut record = snapshot(1, Some("ses_1"), Some(true), Some(false));
    record.cwd = Some("/tmp/p".into());
    runtime.observe_test(record);
    assert_eq!(
        runtime.resume_args().unwrap(),
        args(&["/tmp/p", "--session", "ses_1", "--model", "a/b"])
    );
}

#[test]
fn v2_rejected_replay_option_blocks_hibernation() {
    let (mut runtime, _peer) = test_runtime();
    runtime.replayed_options = args(&["--model", "x"]);
    let mut record = snapshot(1, Some("session"), Some(true), Some(false));
    record.major = Some(2);
    runtime.observe_test(record);
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert!(!runtime.request_shutdown().unwrap());
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
    assert!(runtime.resume_args().is_err());
}

#[test]
fn v2_log_level_uppercase_blocks_hibernation() {
    let launch = Launch::parse(&args(&["--log-level", "DEBUG"]), true, false).unwrap();
    assert_eq!(launch.replayed_options, args(&["--log-level", "DEBUG"]));
    let (mut runtime, _peer) = test_runtime();
    runtime.replayed_options = launch.replayed_options;
    let mut record = snapshot(1, Some("session"), Some(true), Some(false));
    record.major = Some(2);
    runtime.observe_test(record);
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert!(!runtime.request_shutdown().unwrap());
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::NotRequested);
    assert!(runtime.resume_args().is_err());
}

#[test]
fn v2_replay_drops_one_shot_session() {
    let launch = Launch::parse(&args(&["--session", "old", "--standalone"]), true, false).unwrap();
    let (mut runtime, _peer) = test_runtime();
    runtime.replayed_options = launch.replayed_options;
    let mut record = snapshot(1, Some("new"), Some(true), Some(false));
    record.major = Some(2);
    runtime.observe_test(record);
    assert_eq!(runtime.state(), AgentState::Idle);
    assert!(runtime.request_shutdown().unwrap());
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::Preparing);
    assert_eq!(
        runtime.resume_args().unwrap(),
        args(&["/tmp", "--session", "new", "--standalone"])
    );
}

#[test]
fn v1_rejects_a_v2_only_replay_option() {
    let (mut runtime, _peer) = test_runtime();
    runtime.replayed_options = args(&["--standalone"]);
    let mut record = snapshot(1, Some("session"), Some(true), Some(false));
    record.major = Some(1);
    runtime.observe_test(record);
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert!(!runtime.request_shutdown().unwrap());
    assert!(runtime.resume_args().is_err());
}

#[test]
fn diagnostics_report_the_major_and_replay_support() {
    let (mut runtime, _peer) = test_runtime();
    runtime.replayed_options = args(&["--model", "x"]);
    let mut record = snapshot(1, Some("session"), Some(true), Some(false));
    record.major = Some(2);
    runtime.observe_test(record);
    let diagnostics = runtime.diagnostics();
    assert!(diagnostics.contains("major=Some(2)"), "{diagnostics}");
    assert!(diagnostics.contains("replay=false"), "{diagnostics}");

    let (mut runtime, _peer) = test_runtime();
    runtime.observe_test(snapshot(1, Some("session"), Some(true), Some(false)));
    let diagnostics = runtime.diagnostics();
    assert!(diagnostics.contains("major=Some(1)"), "{diagnostics}");
    assert!(diagnostics.contains("replay=true"), "{diagnostics}");
}

#[test]
fn resume_without_a_confirmed_target_is_an_error() {
    let (runtime, _peer) = test_runtime();
    assert_eq!(
        runtime.resume_args().unwrap_err().to_string(),
        "no exact opencode resume target is available"
    );
}

#[test]
fn initial_arguments_are_exact_bytes_and_resume_drops_one_shot_input() {
    let original = vec![
        OsString::from("--model=opus"),
        OsString::from("--session"),
        OsString::from("old-session"),
        OsString::from("--prompt"),
        OsString::from("fix it"),
        OsString::from("--agent"),
        OsString::from("build"),
        OsString::from_vec(vec![0xff]),
        OsString::from("../project"),
    ];
    let launch = Launch::parse(&original, true, false).unwrap();
    assert_eq!(launch.initial, original);
    assert_eq!(
        launch.replayed_options,
        args(&["--model=opus", "--agent", "build"]),
    );

    let (mut runtime, _peer) = test_runtime();
    runtime.replayed_options = launch.replayed_options.clone();
    let mut record = snapshot(1, Some("exact-session-id"), Some(true), Some(false));
    record.cwd = Some("/tmp/actual".into());
    runtime.observe_test(record);
    assert_eq!(
        runtime.resume_args().unwrap(),
        args(&[
            "/tmp/actual",
            "--session",
            "exact-session-id",
            "--model=opus",
            "--agent",
            "build",
        ])
    );
}

#[test]
fn positionals_and_selectors_are_not_replayed() {
    for values in [
        vec!["--session", "session"],
        vec!["-s", "session"],
        vec!["--continue"],
        vec!["-c", "prompt"],
        vec!["--fork"],
        vec!["--prompt", "fix it"],
        vec!["../project"],
    ] {
        let launch = Launch::parse(&args(&values), true, false).unwrap();
        assert!(!launch.unsupervised, "{values:?}");
        assert!(launch.replayed_options.is_empty(), "{values:?}");
        let (mut runtime, _peer) = test_runtime();
        runtime.replayed_options = launch.replayed_options.clone();
        runtime.observe_test(snapshot(1, Some("new"), Some(true), Some(false)));
        assert_eq!(
            runtime.resume_args().unwrap(),
            args(&["/tmp", "--session", "new"]),
            "{values:?}"
        );
    }
}

#[test]
fn boolean_options_do_not_consume_positionals() {
    let launch = Launch::parse(
        &args(&["--no-replay", "--demo", "initial prompt"]),
        true,
        false,
    )
    .unwrap();
    assert_eq!(launch.replayed_options, args(&["--no-replay", "--demo"]));
    let (mut runtime, _peer) = test_runtime();
    runtime.replayed_options = launch.replayed_options.clone();
    runtime.observe_test(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(
        runtime.resume_args().unwrap(),
        args(&["/tmp", "--session", "session", "--no-replay", "--demo",])
    );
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
    runtime.observe_test(snapshot(1, Some("session"), Some(true), Some(false)));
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
        args(&["/tmp", "--session", "session"])
    );
    assert!(!runtime.request_shutdown().unwrap());
}

#[test]
fn truncated_control_record_revokes_confirmed_target() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(1, Some("session"), Some(true), Some(false)));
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
    runtime.observe_test(snapshot(1, Some("session"), Some(true), Some(false)));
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
        runtime.observe_test(snapshot(1, Some("session"), Some(true), Some(false)));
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
    runtime.observe_test(snapshot(1, Some("session-a"), Some(true), Some(false)));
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
    runtime.observe_test(snapshot(2, Some("session-b"), Some(true), Some(false)));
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
    runtime.observe_test(snapshot(1, Some("session"), Some(true), Some(false)));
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
    runtime.observe_test(snapshot(1, Some("session"), Some(true), Some(false)));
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
    runtime.observe_test(snapshot(2, Some("session"), Some(true), Some(true)));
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
    runtime.observe_test(snapshot(1, Some("session"), Some(true), Some(false)));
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
        "cwd": "/tmp",
        "seq": 1,
        "auth": "secret",
    });
    let rejected = serde_json::json!({
        "version": 1,
        "type": "rejected",
        "request_id": commit_request["request_id"],
        "session_id": "session",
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
    runtime.observe_test(snapshot(1, Some("session"), Some(true), Some(false)));
    assert!(runtime.resume_target().is_some());
    runtime.accepted = true;
    runtime.accepted_at = Some(Instant::now() - SHUTDOWN_TIMEOUT);
    assert!(runtime.shutdown_poll(true).is_err());
    assert_eq!(runtime.shutdown_status(), ShutdownStatus::Requested);
    assert_eq!(runtime.state(), AgentState::Unknown);
    assert!(runtime.resume_target().is_none());
    assert!(runtime.disconnected());
}

#[test]
fn ready_request_commits_only_when_quiescent() {
    let (mut runtime, mut peer) = test_runtime();
    runtime.set_client_pid(std::process::id());
    runtime.pump(&[]).unwrap();
    runtime.observe_test(snapshot(1, Some("session"), Some(true), Some(false)));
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
    runtime.observe_test(snapshot(1, Some("session"), Some(true), Some(false)));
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
