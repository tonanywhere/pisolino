use crate::adapter::pi::{protocol::PiRecord, runtime::PiRuntime};
use std::{ffi::OsString, io::Read, os::unix::net::UnixListener, time::Duration};

pub(super) fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(|value| OsString::from(*value)).collect()
}

pub(super) fn wire_snapshot(record: &PiRecord) -> Vec<u8> {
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
    }))
    .unwrap()
}

pub(super) fn snapshot(
    seq: u64,
    session_id: &str,
    session_file: Option<&str>,
    saved_history: Option<bool>,
    busy: Option<bool>,
) -> PiRecord {
    PiRecord {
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
    }
}

pub(super) fn test_runtime() -> (PiRuntime, std::os::unix::net::UnixStream) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    listener.set_nonblocking(true).unwrap();
    let (runtime, peer) = PiRuntime::for_test(directory, listener, path, "secret".into());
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
    let error = stream
        .read_exact(&mut byte)
        .expect_err("unexpected lifecycle record");
    assert!(
        matches!(
            error.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ),
        "lifecycle stream closed while waiting for a record: {error}"
    );
}
