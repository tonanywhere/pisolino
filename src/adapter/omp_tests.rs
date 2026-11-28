use super::runtime::OmpRuntime;
use crate::adapter::omp::protocol::OmpRecord;
use std::{ffi::OsString, io::Read, time::Duration};

pub(super) fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(|value| OsString::from(*value)).collect()
}

pub(super) fn wire_snapshot(record: &OmpRecord) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "version": record.version,
        "type": record.record_type.as_deref(),
        "request_id": record.request_id.as_deref(),
        "seq": record.seq,
        "auth": record.token.as_deref(),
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
pub(super) fn snapshot(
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
        token: Some("secret".into()),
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

pub(super) fn test_runtime() -> (OmpRuntime, std::os::unix::net::UnixStream) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("control.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    listener.set_nonblocking(true).unwrap();
    let (runtime, peer) = OmpRuntime::for_test(directory, listener, path, "secret".into());
    peer.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    (runtime, peer)
}

pub(super) fn read_line(stream: &mut std::os::unix::net::UnixStream) -> String {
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

pub(super) fn assert_no_record(stream: &mut std::os::unix::net::UnixStream) {
    let mut byte = [0u8; 1];
    assert!(stream.read_exact(&mut byte).is_err());
}
