use super::{agent, agent_with, runtime::OpencodeRuntime, Driver};
use crate::adapter::{opencode::protocol::OpencodeRecord, Agent, AgentDriver};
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
        major: Some(1),
        record_type: Some("snapshot".into()),
        request_id: None,
        seq: Some(seq),
        token: Some("secret".into()),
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
    for blocked in [
        "OPENCODE_TUI_CONFIG",
        "OPENCODE_PURE",
        "OPENCODE_CLI_CONFIG_CONTENT",
    ] {
        assert!(
            matches!(
                agent_with("opencode", &[], true, |name| name == blocked).unwrap(),
                Agent::Unsupervised { .. }
            ),
            "{blocked}"
        );
    }
    let Agent::Supervised(driver) = agent_with("opencode2", &[], true, |_| false).unwrap() else {
        panic!("a supervised launch was expected");
    };
    assert_eq!(driver.program(), "opencode2");
}

#[test]
fn user_cli_config_content_is_unsupervised() {
    let command = args(&["--standalone"]);
    assert!(matches!(
        agent_with("opencode2", &command, true, |name| name == "OPENCODE_CLI_CONFIG_CONTENT")
            .unwrap(),
        Agent::Unsupervised { program: "opencode2", args: a, exec: true } if a == command
    ));
}

#[test]
fn supervised_launch_installs_the_tui_reporter_without_touching_argv() {
    let mut driver = Driver::new("opencode", &[], true, false).unwrap();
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

    let token = env
        .get(OsStr::new("PISOLINO_OPENCODE_AUTH"))
        .expect("token env");
    assert_eq!(token.len(), 64);
    assert!(token
        .to_str()
        .is_some_and(|value| value.bytes().all(|byte| byte.is_ascii_hexdigit())));

    let config_path = PathBuf::from(
        env.get(OsStr::new("OPENCODE_TUI_CONFIG"))
            .expect("tui config env"),
    );
    let config: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&config_path).unwrap()).unwrap();
    let reporter_path = PathBuf::from(config["plugin"][0].as_str().expect("reporter path"));
    assert!(reporter_path.ends_with("opencode_plugin.ts"));
    assert!(reporter_path.is_file());
    let reporter_directory = reporter_path.parent().expect("reporter directory");
    assert!(reporter_directory.file_name().is_some_and(|name| name
        .to_string_lossy()
        .starts_with("pisolino-opencode-plugin-")));
    for name in ["opencode_socket_writer.ts", "opencode_shutdown_gate.ts"] {
        assert!(reporter_directory.join(name).is_file(), "{name}");
    }
    let cli_content = env
        .get(OsStr::new("OPENCODE_CLI_CONFIG_CONTENT"))
        .expect("cli config env");
    let cli_config: serde_json::Value =
        serde_json::from_str(cli_content.to_str().expect("cli config is utf-8")).unwrap();
    let plugins = cli_config["plugins"].as_array().expect("plugins array");
    let v2_reporter = PathBuf::from(
        plugins
            .last()
            .and_then(serde_json::Value::as_str)
            .expect("v2 reporter path"),
    );
    assert_eq!(v2_reporter.file_name(), Some(OsStr::new("v2")));
    assert!(v2_reporter.join("tui.ts").is_file());
    assert_eq!(
        v2_reporter.parent(),
        Some(reporter_directory),
        "the v2 reporter shares the reporter directory"
    );
    let socket_directory = socket_path.parent().unwrap().to_path_buf();
    let reporter_directory = reporter_directory.to_path_buf();
    drop(launch.runtime);
    assert!(!socket_directory.exists(), "socket directory leaked");
    assert!(!reporter_directory.exists(), "reporter directory leaked");
}

#[test]
fn resume_hint_uses_spec_program() {
    let driver = Driver::new("opencode2", &[], true, false).unwrap();
    assert_eq!(driver.program(), "opencode2");
    assert_eq!(driver.label(), "opencode2");
    assert_eq!(
        driver.resume_hint(&args(&["--session", "ses_1"])),
        "Resume this session with\nopencode2 '--session' 'ses_1'"
    );
}
