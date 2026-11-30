use super::*;
use crate::adapter::claude::tests::{args, record};
use serde_json::json;
use std::{fs::File, path::Path};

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
    runtime.pump(&[PollFlags::IN]).unwrap();
    assert_eq!(runtime.state(), AgentState::Idle);
    (runtime, peer)
}

#[test]
fn pump_folds_datagrams_into_idle_state() {
    let (runtime, _peer) = idle_runtime(None, true);
    assert_eq!(runtime.resume_target_id(), Some("s"));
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
    assert!(!missing.request_shutdown().unwrap());

    let absent_path = directory.path().join("absent.jsonl");
    let (mut absent, _) = idle_runtime(Some(&absent_path), true);
    assert!(!absent.request_shutdown().unwrap());

    let empty_path = directory.path().join("empty.jsonl");
    File::create(&empty_path).unwrap();
    let (mut empty, _) = idle_runtime(Some(&empty_path), true);
    assert!(!empty.request_shutdown().unwrap());

    let fresh_path = directory.path().join("fresh.jsonl");
    std::fs::write(&fresh_path, b"{}\n").unwrap();
    File::options()
        .write(true)
        .open(&fresh_path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(1))
        .unwrap();
    let (mut fresh, _) = idle_runtime(Some(&fresh_path), true);
    assert!(!fresh.request_shutdown().unwrap());

    let (mut ready, _) = idle_runtime(Some(&path), true);
    assert!(ready.request_shutdown().unwrap());
    assert_eq!(ready.shutdown_status(), ShutdownStatus::Requested);
    assert_eq!(ready.shutdown_poll(true).unwrap(), Some(&b"\x03"[..]));
    ready.cancel_shutdown();
    assert_eq!(ready.shutdown_status(), ShutdownStatus::NotRequested);

    let (mut disabled, _) = idle_runtime(Some(&path), false);
    assert!(!disabled.request_shutdown().unwrap());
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
    assert!(!orphan.request_shutdown().unwrap());
}

#[test]
fn interrupt_exit_accepts_only_the_conventional_ctrl_c_code() {
    use std::os::unix::process::ExitStatusExt;
    let (runtime, _peer) = test_runtime(true);
    assert!(runtime.accepts_interrupt_exit(&std::process::ExitStatus::from_raw(130 << 8)));
    assert!(!runtime.accepts_interrupt_exit(&std::process::ExitStatus::from_raw(0)));
    assert!(!runtime.accepts_interrupt_exit(&std::process::ExitStatus::from_raw(1 << 8)));
    assert!(
        !runtime.accepts_interrupt_exit(&std::process::ExitStatus::from_raw(
            signal_hook::consts::SIGINT
        ))
    );
}

#[test]
fn shutdown_poll_repeats_then_times_out() {
    let (mut runtime, _peer) = test_runtime(true);
    assert_eq!(runtime.shutdown_poll(true).unwrap(), None);
    runtime.shutdown_started = Some(Instant::now() - SHUTDOWN_TIMEOUT - Duration::from_secs(1));
    assert!(runtime.shutdown_poll(true).is_err());
    runtime.shutdown_started = Some(Instant::now());
    runtime.next_shutdown = Instant::now() - Duration::from_millis(1);
    assert_eq!(runtime.shutdown_poll(true).unwrap(), Some(&b"\x03"[..]));
    assert_eq!(runtime.shutdown_poll(true).unwrap(), None);
}
