use super::{agent, agent_with, runtime::OpencodeRuntime, Driver};
use crate::{
    adapter::{opencode::protocol::OpencodeRecord, Agent, AgentDriver},
    supervisor::manual_command,
};
use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(|value| OsString::from(*value)).collect()
}

pub(super) fn snapshot(
    seq: u64,
    session_id: Option<&str>,
    saved_history: Option<bool>,
    busy: Option<bool>,
) -> OpencodeRecord {
    OpencodeRecord {
        version: Some(1),
        record_type: Some("snapshot".into()),
        request_id: None,
        seq: Some(seq),
        auth: Some("secret".into()),
        session_id: session_id.map(str::to_owned),
        cwd: Some("/tmp".into()),
        saved_history,
        busy,
    }
}

pub(super) fn test_runtime() -> (OpencodeRuntime, std::os::unix::net::UnixStream) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("control.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    listener.set_nonblocking(true).unwrap();
    let (runtime, peer) = OpencodeRuntime::for_test(directory, listener, path, "secret".into());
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

#[test]
fn noninteractive_invocations_exec_the_real_opencode() {
    let command = args(&["run", "hi"]);
    assert!(matches!(
        agent(&command, true).unwrap(),
        Agent::Unsupervised { program: "opencode", args: a, exec: true } if a == command
    ));
}

#[test]
fn a_user_tui_config_or_pure_launch_is_unsupervised() {
    for blocked in ["OPENCODE_TUI_CONFIG", "OPENCODE_PURE"] {
        assert!(
            matches!(
                agent_with(&[], true, |name| name == blocked).unwrap(),
                Agent::Unsupervised { .. }
            ),
            "{blocked}"
        );
    }
    assert!(matches!(
        agent_with(&[], true, |_| false).unwrap(),
        Agent::Supervised(_)
    ));
}

#[test]
fn supervised_launch_installs_the_tui_plugin_without_touching_argv() {
    let mut driver = Driver::new(&[], true, false).unwrap();
    let initial = driver.initial_args();
    let launch = driver.launch(&initial).unwrap();
    assert!(launch.args.is_empty());
    let env: HashMap<OsString, OsString> = launch.env.into_iter().collect();

    let socket = env
        .get(OsStr::new("PISOLINO_OPENCODE_SOCKET"))
        .expect("socket env");
    let socket_path = Path::new(socket);
    assert_eq!(socket_path.file_name(), Some(OsStr::new("control.sock")));
    assert!(socket_path
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name.to_string_lossy().starts_with("pisolino-opencode-")));

    let auth = env
        .get(OsStr::new("PISOLINO_OPENCODE_AUTH"))
        .expect("auth env");
    assert_eq!(auth.len(), 64);
    assert!(auth
        .to_str()
        .is_some_and(|value| value.bytes().all(|byte| byte.is_ascii_hexdigit())));

    let config_path = PathBuf::from(
        env.get(OsStr::new("OPENCODE_TUI_CONFIG"))
            .expect("tui config env"),
    );
    let config: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&config_path).unwrap()).unwrap();
    let plugin_path = PathBuf::from(config["plugin"][0].as_str().expect("plugin path"));
    assert!(plugin_path.ends_with("opencode_plugin.ts"));
    assert!(plugin_path.is_file());
    let plugin_directory = plugin_path.parent().expect("plugin directory");
    assert!(plugin_directory.file_name().is_some_and(|name| name
        .to_string_lossy()
        .starts_with("pisolino-opencode-plugin-")));
    for name in ["opencode_socket_writer.ts", "opencode_shutdown_gate.ts"] {
        assert!(plugin_directory.join(name).is_file(), "{name}");
    }
    let socket_directory = socket_path.parent().unwrap().to_path_buf();
    let plugin_directory = plugin_directory.to_path_buf();
    drop(launch.runtime);
    assert!(!socket_directory.exists(), "socket directory leaked");
    assert!(!plugin_directory.exists(), "plugin directory leaked");
}

#[test]
fn final_exit_hint_is_the_manual_resume_command() {
    let driver = Driver::new(&[], true, false).unwrap();
    let resume = args(&["--session", "ses_1"]);
    assert_eq!(
        driver.final_exit_hint(&resume),
        format!(
            "Resume this session with\n{}",
            manual_command("opencode", &resume)
        )
    );
}
