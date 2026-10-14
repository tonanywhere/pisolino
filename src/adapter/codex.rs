mod protocol;

use super::{AgentAdapter, AgentDriver, AgentState, ResumeTarget};
use crate::Result;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    path::PathBuf,
};

const NON_INTERACTIVE: &[&str] = &[
    "exec",
    "review",
    "fork",
    "login",
    "logout",
    "app-server",
    "agents",
    "queue",
    "delete",
    "archive",
    "completion",
    "features",
    "update",
    "mcp",
    "plugin",
    "doctor",
    "cloud",
    "sandbox",
    "debug",
    "apply",
    "help",
    "unarchive",
    "migrate-rollouts",
    "remote-control",
    "exec-server",
    "--version",
    "-V",
    "--help",
    "-h",
];

#[derive(Debug)]
pub struct Launch {
    pub initial: Vec<OsString>,
    pub persistent: Vec<OsString>,
    pub cwd: PathBuf,
    pub raw: Vec<OsString>,
    pub passthrough: bool,
}

pub struct Driver {
    launch: Launch,
    upstream: PathBuf,
    permissions: Option<String>,
}

impl Driver {
    pub fn new(args: &[OsString]) -> Result<Self> {
        let home = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".codex")))
            .ok_or("cannot resolve Codex home")?;
        Ok(Self {
            launch: Launch::parse(args)?,
            upstream: home.join("app-server-control/app-server-control.sock"),
            permissions: None,
        })
    }
}

impl AgentDriver for Driver {
    fn program(&self) -> &'static str {
        "codex"
    }
    fn label(&self) -> &'static str {
        "Codex"
    }
    fn initial_args(&mut self) -> Vec<OsString> {
        std::mem::take(&mut self.launch.initial)
    }
    fn connected_args(&self, args: &[OsString], endpoint: &std::path::Path) -> Vec<OsString> {
        let mut args = args.to_vec();
        args.extend([
            "--remote".into(),
            format!("unix://{}", endpoint.display()).into(),
        ]);
        args
    }
    fn upstream(&self) -> &std::path::Path {
        &self.upstream
    }
    fn prepare(&mut self, args: &[OsString]) -> Result<()> {
        if !self.upstream.exists() {
            let status = std::process::Command::new("codex")
                .args(["app-server", "daemon", "start"])
                .status()?;
            if !status.success() {
                return Err("could not start the shared Codex server".into());
            }
        }
        let cwd = Launch::parse(args)?.cwd;
        self.permissions = check_configuration(&self.upstream, &cwd)?;
        if self
            .launch
            .persistent
            .iter()
            .any(|arg| arg == "-s" || arg == "--sandbox")
        {
            self.permissions = None;
        }
        Ok(())
    }
    fn new_adapter(&self) -> Box<dyn AgentAdapter> {
        let mut adapter = Codex::new(self.launch.persistent.clone());
        adapter.permissions = self.permissions.clone();
        Box::new(adapter)
    }
    fn passthrough_args(&self) -> Option<&[OsString]> {
        self.launch
            .passthrough
            .then_some(self.launch.raw.as_slice())
    }
}

impl Launch {
    pub fn parse(args: &[OsString]) -> Result<Self> {
        if args
            .first()
            .and_then(|arg| arg.to_str())
            .is_some_and(|arg| NON_INTERACTIVE.contains(&arg))
        {
            return Ok(Self {
                initial: Vec::new(),
                persistent: Vec::new(),
                cwd: std::env::current_dir()?,
                raw: args.to_vec(),
                passthrough: true,
            });
        }
        if args.len() == 1 && args[0] == "resume" {
            return Ok(Self {
                initial: Vec::new(),
                persistent: Vec::new(),
                cwd: std::env::current_dir()?,
                raw: args.to_vec(),
                passthrough: true,
            });
        }
        let mut persistent = Vec::new();
        let mut cwd = std::env::current_dir()?;
        let mut index = 0;
        let mut positional = false;
        while index < args.len() {
            let arg = args[index]
                .to_str()
                .ok_or("Codex option is not valid UTF-8")?;
            match arg {
                "resume" if !positional => {
                    match args.get(index + 1) {
                        None => index += 1,
                        Some(id) => {
                            if id.to_string_lossy().starts_with('-') {
                                index += 1;
                            } else {
                                index += 2;
                            }
                        }
                    }
                }
                "-C" | "--cd" | "-m" | "--model" | "-s" | "--sandbox" |
                "-a" | "--ask-for-approval" | "-i" | "--image" | "--remote" => {
                    let value = args.get(index + 1).ok_or("missing Codex option value")?;
                    if matches!(arg, "-C" | "--cd") {
                        cwd = std::fs::canonicalize(value)?;
                    } else if !matches!(arg, "-i" | "--image" | "--remote") {
                        persistent.extend([args[index].clone(), value.clone()]);
                    }
                    index += 2;
                }
                "--no-alt-screen" | "--approve-for-me" => {
                    persistent.push(args[index].clone()); index += 1;
                }
                arg if arg.starts_with('-') => return Err(format!("unsupported Codex option {arg}; custom profiles, -c, private servers and worktrees require additional compatibility checks").into()),
                _ if !positional && index + 1 == args.len() => {
                    if NON_INTERACTIVE.contains(&arg) {
                        return Err("only interactive Codex and explicit resume are supported".into());
                    }
                    positional = true; index += 1;
                }
                _ => return Err("ambiguous Codex arguments; use explicit option/value pairs and a final prompt".into()),
            }
        }
        let mut initial = Vec::new();
        let mut source = args.iter();
        while let Some(arg) = source.next() {
            if arg == "-C" || arg == "--cd" || arg == "--remote" {
                source.next();
            } else {
                initial.push(arg.clone());
            }
        }
        // Remote mode does not inherit the local launch directory implicitly.
        initial.extend(["-C".into(), cwd.clone().into_os_string()]);
        Ok(Self {
            initial,
            persistent,
            cwd,
            raw: args.to_vec(),
            passthrough: false,
        })
    }
}

fn check_configuration(
    upstream: &std::path::Path,
    cwd: &std::path::Path,
) -> Result<Option<String>> {
    use std::{os::unix::net::UnixStream, time::Duration};
    use tungstenite::Message;
    let stream =
        crate::interrupt::InterruptSafe(crate::interrupt::retry(|| UnixStream::connect(upstream))?);
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let (mut socket, _) = tungstenite::client("ws://localhost/rpc", stream)?;
    let mut rpc = |id: u64, method: &str, params: Value| -> Result<protocol::Message> {
        socket.send(Message::Text(
            serde_json::json!({"id": id, "method": method, "params": params})
                .to_string()
                .into(),
        ))?;
        let expected_id = id.to_string();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if std::time::Instant::now() >= deadline {
                return Err("Codex configuration check timed out".into());
            }
            if let Message::Text(text) = socket.read()? {
                let response = protocol::parse(text.as_str())?;
                if response.id.as_deref() != Some(expected_id.as_str()) {
                    continue;
                }
                if response.error_present {
                    return Err(format!("Codex rejected configuration check for {method}").into());
                }
                if method == "initialize" {
                    socket.send(Message::Text(
                        serde_json::json!({"method": "initialized"})
                            .to_string()
                            .into(),
                    ))?;
                }
                return Ok(response);
            }
        }
    };
    rpc(
        1,
        "initialize",
        serde_json::json!({"clientInfo": {"name": "pisolino", "version": env!("CARGO_PKG_VERSION")}}),
    )?;
    let response = rpc(
        2,
        "config/read",
        serde_json::json!({"cwd": cwd, "includeLayers": false}),
    )?;
    if response.result.config_workspace_root_count > 1 {
        return Err("multiple workspace roots are not supported by this Codex transport; use the normal codex command".into());
    }
    let _ = socket.close(None);
    Ok(response.result.config_default_permissions)
}

enum PendingThread {
    User { resumed: bool },
    Auxiliary,
}

pub struct Codex {
    permissions: Option<String>,
    effective_permissions: Option<String>,
    network_access: Option<bool>,
    workspace_count: usize,
    target: Option<ResumeTarget>,
    persisted: bool,
    pending: HashMap<String, PendingThread>,
    states: HashMap<String, AgentState>,
    requests: HashSet<String>,
    commands: HashSet<String>,
    persistent: Vec<OsString>,
    fault: bool,
    selections: usize,
}

impl Codex {
    pub fn new(persistent: Vec<OsString>) -> Self {
        Self {
            permissions: None,
            effective_permissions: None,
            network_access: None,
            workspace_count: 0,
            target: None,
            persisted: false,
            pending: HashMap::new(),
            states: HashMap::new(),
            requests: HashSet::new(),
            commands: HashSet::new(),
            persistent,
            fault: false,
            selections: 0,
        }
    }
    pub fn invalidate(&mut self) {
        self.fault = true;
    }
    pub fn diagnostics(&self) -> String {
        let target = self
            .target
            .as_ref()
            .map(|target| target.session_id.as_str())
            .unwrap_or("");
        format!(
            "state={:?} saved={} selections={} requests={} commands={} threads={:?} profile={:?} network={:?} roots={} target={} fault={}",
            self.state(),
            self.persisted,
            self.selections,
            self.requests.len(),
            self.commands.len(),
            self.states,
            self.effective_permissions,
            self.network_access,
            self.workspace_count,
            target,
            self.fault
        )
    }
    fn knows(&self, id: &str) -> bool {
        self.states.contains_key(id)
    }
    fn status_type(status: Option<&str>) -> AgentState {
        match status {
            Some("idle") => AgentState::Idle,
            Some("active") => AgentState::Busy,
            _ => AgentState::Unknown,
        }
    }
}

fn auxiliary_request(value: &Value) -> bool {
    value["params"]["ephemeral"].as_bool() == Some(true)
        && value["params"]["threadSource"]
            .as_str()
            .is_some_and(|source| source != "user")
}

fn auxiliary_message(message: &protocol::Message) -> bool {
    message.params.ephemeral == Some(true)
        && message
            .params
            .thread_source
            .as_deref()
            .is_some_and(|source| source != "user")
}

impl Codex {
    fn observe_client_message(&mut self, message: &protocol::Message) {
        let method = message.method.as_deref().unwrap_or("");
        if let Some(id) = message.id.clone() {
            if !message.method_present {
                self.requests.remove(&id);
            }
            if matches!(method, "thread/start" | "thread/resume" | "thread/fork") {
                self.selections += 1;
                if self.pending.len() >= 512 {
                    self.fault = true;
                    return;
                }
                let pending = if auxiliary_message(message) {
                    PendingThread::Auxiliary
                } else {
                    PendingThread::User {
                        resumed: method == "thread/resume",
                    }
                };
                self.pending.insert(id, pending);
            }
        }
        if matches!(
            method,
            "turn/start"
                | "turn/steer"
                | "thread/shellCommand"
                | "thread/compact/start"
                | "review/start"
        ) {
            if let Some(id) = message.params.thread_id.as_deref() {
                if self.knows(id) {
                    self.states.insert(id.into(), AgentState::Busy);
                }
            }
        }
    }

    fn observe_server_message(&mut self, message: &protocol::Message) {
        if let Some(id) = message.id.as_ref().filter(|_| !message.method_present) {
            if let Some(pending) = self.pending.remove(id) {
                self.selections = self.selections.saturating_sub(1);
                let thread = &message.result.thread;
                if matches!(pending, PendingThread::Auxiliary) {
                    if let Some(id) = thread.id.as_deref() {
                        if self.states.len() >= 512 {
                            self.fault = true;
                        } else {
                            self.states.insert(
                                id.into(),
                                Self::status_type(thread.status_type.as_deref()),
                            );
                        }
                    }
                    return;
                }
                self.effective_permissions = message.result.active_permission_profile.clone();
                self.network_access = message.result.network_access;
                self.workspace_count = message.result.workspace_count;
                if thread.ephemeral == Some(true) || thread.parent_id.is_some() {
                    self.fault = true;
                    return;
                }
                if let (Some(id), Some(cwd)) = (
                    thread.id.as_deref(),
                    message.result.cwd.as_deref().or(thread.cwd.as_deref()),
                ) {
                    self.states
                        .insert(id.into(), Self::status_type(thread.status_type.as_deref()));
                    self.target = Some(ResumeTarget {
                        session_id: id.into(),
                        cwd: cwd.into(),
                    });
                    self.persisted = matches!(pending, PendingThread::User { resumed: true })
                        || thread
                            .path
                            .as_deref()
                            .is_some_and(|path| std::path::Path::new(path).is_file())
                        || thread.turns_nonempty;
                } else {
                    self.fault = true;
                }
            }
        }

        let method = message.method.as_deref().unwrap_or("");
        let thread_id = message.params.thread_id.as_deref();
        if method == "thread/started"
            && message
                .params
                .thread
                .parent_id
                .as_deref()
                .is_some_and(|parent| self.knows(parent))
        {
            if let Some(id) = message.params.thread.id.as_deref() {
                if self.states.len() >= 512 {
                    self.fault = true;
                    return;
                }
                self.states.insert(
                    id.into(),
                    Self::status_type(message.params.thread.status_type.as_deref()),
                );
            }
        }
        if !thread_id.is_some_and(|id| self.knows(id)) {
            return;
        }
        let id = thread_id.unwrap();
        match method {
            "thread/status/changed" => {
                if message.params.status_type.as_deref() == Some("notLoaded")
                    && self
                        .target
                        .as_ref()
                        .is_some_and(|target| target.session_id != id)
                {
                    self.states.remove(id);
                } else {
                    self.states.insert(
                        id.into(),
                        Self::status_type(message.params.status_type.as_deref()),
                    );
                }
            }
            "turn/started" => {
                self.states.insert(id.into(), AgentState::Busy);
            }
            "turn/completed" => {
                if self
                    .target
                    .as_ref()
                    .is_some_and(|target| target.session_id == id)
                {
                    self.persisted = true;
                }
            }
            "thread/closed" => {
                if self
                    .target
                    .as_ref()
                    .is_some_and(|target| target.session_id == id)
                {
                    self.fault = true;
                } else {
                    self.states.remove(id);
                }
            }
            "item/started"
                if message.params.item.item_type.as_deref() == Some("commandExecution") =>
            {
                if let Some(item) = message.params.item.id.as_deref() {
                    self.commands.insert(item.into());
                }
            }
            "item/completed" => {
                let item = &message.params.item;
                if item.item_type.as_deref() != Some("commandExecution")
                    || item.exit_code_number
                    || matches!(item.status.as_deref(), Some("failed" | "declined"))
                {
                    if let Some(item) = item.id.as_deref() {
                        self.commands.remove(item);
                    }
                }
            }
            "serverRequest/resolved" => {
                if let Some(request_id) = message.params.request_id.as_ref() {
                    self.requests.remove(request_id);
                }
            }
            _ => {}
        }
        if matches!(method, "item/started" | "item/completed")
            && message.params.item.item_type.as_deref() == Some("collabAgentToolCall")
        {
            for receiver in &message.params.item.receiver_thread_ids {
                let state = match message
                    .params
                    .item
                    .agent_statuses
                    .get(receiver)
                    .map(String::as_str)
                {
                    Some("pendingInit" | "running") => AgentState::Busy,
                    Some("completed" | "interrupted" | "errored" | "shutdown" | "notFound") => {
                        AgentState::Idle
                    }
                    _ => AgentState::Unknown,
                };
                if self.states.len() >= 512 {
                    self.fault = true;
                    break;
                }
                self.states.insert(receiver.clone(), state);
            }
        }
        if message.id.is_some() && message.method_present {
            self.requests.insert(message.id.clone().unwrap());
        }
        if self.requests.len() > 512 || self.commands.len() > 512 {
            self.fault = true;
        }
    }
}

impl AgentAdapter for Codex {
    fn prepare_client(&mut self, message: &mut Value) -> bool {
        if auxiliary_request(message) {
            return false;
        }
        let Some(profile) = &self.permissions else {
            return false;
        };
        if matches!(
            message["method"].as_str(),
            Some("thread/start" | "thread/resume" | "thread/fork")
        ) && message["params"]["permissions"].is_null()
        {
            message["params"]["permissions"] = Value::String(profile.clone());
            message["params"]["sandbox"] = Value::Null;
            return true;
        }
        false
    }
    fn prepare_client_text(&mut self, text: &mut tungstenite::Utf8Bytes) -> bool {
        let Ok(message) = protocol::parse(text.as_str()) else {
            self.invalidate();
            return false;
        };
        let mut changed = false;
        if !auxiliary_message(&message) {
            if let Some(profile) = self.permissions.as_deref() {
                if matches!(
                    message.method.as_deref(),
                    Some("thread/start" | "thread/resume" | "thread/fork")
                ) && message.params.permissions_null
                {
                    if let Some(rewritten) = protocol::rewrite_permissions(text.as_str(), profile) {
                        *text = rewritten.into();
                        changed = true;
                    }
                }
            }
        }
        self.observe_client_message(&message);
        changed
    }
    fn observe_server_text(&mut self, text: &str) {
        match protocol::parse(text) {
            Ok(message) => self.observe_server_message(&message),
            Err(_) => self.invalidate(),
        }
    }
    fn invalidate(&mut self) {
        Codex::invalidate(self);
    }
    fn diagnostics(&self) -> String {
        Codex::diagnostics(self)
    }
    fn state(&self) -> AgentState {
        if self.fault || self.selections > 0 {
            return AgentState::Unknown;
        }
        let Some(target) = &self.target else {
            return AgentState::Unknown;
        };
        if !self.persisted {
            return AgentState::Unknown;
        }
        if !self.requests.is_empty()
            || !self.commands.is_empty()
            || self.states.values().any(|state| *state == AgentState::Busy)
        {
            return AgentState::Busy;
        }
        if self
            .states
            .values()
            .any(|state| *state == AgentState::Unknown)
        {
            return AgentState::Unknown;
        }
        self.states
            .get(&target.session_id)
            .copied()
            .unwrap_or(AgentState::Unknown)
    }
    fn resume_target(&self) -> Option<&ResumeTarget> {
        self.target.as_ref()
    }
    fn observe_client(&mut self, message: &Value) {
        self.observe_client_message(&protocol::from_value(message));
    }
    fn observe_server(&mut self, message: &Value) {
        self.observe_server_message(&protocol::from_value(message));
    }
    fn resume_args(&self) -> Result<Vec<OsString>> {
        let target = self
            .target
            .as_ref()
            .ok_or("no exact resume target is available")?;
        let mut args = vec!["resume".into(), target.session_id.clone().into()];
        args.extend(self.persistent.clone());
        args.extend(["-C".into(), target.cwd.clone().into_os_string()]);
        Ok(args)
    }
    fn exit_input(&self) -> &'static [u8] {
        b"\x03"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn feature_threads_keep_restricted_permissions_when_a_global_profile_is_selected() {
        let mut adapter = Codex::new(Vec::new());
        adapter.permissions = Some("workspace_write".into());
        let mut request = json!({"method": "thread/start", "params": {
            "ephemeral": true, "threadSource": "thread_title", "sandbox": "read-only"
        }});
        assert!(!adapter.prepare_client(&mut request));
        assert_eq!(request["params"]["sandbox"], "read-only");
        assert!(request["params"]["permissions"].is_null());
    }

    #[test]
    fn text_permission_rewrite_preserves_unknown_payloads_and_state() {
        let mut adapter = Codex::new(Vec::new());
        adapter.permissions = Some("workspace_write".into());
        let mut text: tungstenite::Utf8Bytes = r#"{"unknown":{"attachments":[1,2,3]},"method":"thread/start","params":{"input":[{"text":"keep"}],"permissions":null,"sandbox":{"preserve":true}},"id":7}"#.into();
        assert!(adapter.prepare_client_text(&mut text));
        let value: Value = serde_json::from_str(text.as_str()).unwrap();
        assert_eq!(value["unknown"]["attachments"], json!([1, 2, 3]));
        assert_eq!(value["params"]["input"], json!([{"text": "keep"}]));
        assert_eq!(value["params"]["permissions"], "workspace_write");
        assert!(value["params"]["sandbox"].is_null());
        assert!(adapter.pending.contains_key("7"));
        assert_eq!(adapter.selections, 1);
    }

    #[test]
    fn text_permission_rewrite_injects_missing_and_null_params() {
        for input in [
            r#"{"before":1,"method":"thread/start","after":2}"#,
            r#"{"before":1,"method":"thread/start","params":null,"after":2}"#,
        ] {
            let mut adapter = Codex::new(Vec::new());
            adapter.permissions = Some("workspace_write".into());
            let mut text: tungstenite::Utf8Bytes = input.into();
            assert!(adapter.prepare_client_text(&mut text));
            let value: Value = serde_json::from_str(text.as_str()).unwrap();
            assert_eq!(value["params"]["permissions"], "workspace_write");
            assert!(value["params"]["sandbox"].is_null());
            assert_eq!(value["before"], json!(1));
            assert_eq!(value["after"], json!(2));
        }
    }

    #[test]
    fn duplicate_agent_status_without_status_erases_previous_state() {
        let later_updates = [
            r#"{"method":"item/completed","params":{"threadId":"target","item":{"type":"collabAgentToolCall","receiverThreadIds":["receiver"],"agentsStates":{"receiver":{"status":null}}}}}"#,
            r#"{"method":"item/completed","params":{"threadId":"target","item":{"type":"collabAgentToolCall","receiverThreadIds":["receiver"],"agentsStates":{"receiver":{}}}}}"#,
        ];
        for later in later_updates {
            let mut adapter = Codex::new(Vec::new());
            let mut request: tungstenite::Utf8Bytes =
                r#"{"id":1,"method":"thread/start","params":{}}"#.into();
            assert!(!adapter.prepare_client_text(&mut request));
            adapter.observe_server_text(
                r#"{"id":1,"result":{"cwd":"/tmp","thread":{"id":"target","status":{"type":"idle"},"turns":[1]}}}"#,
            );
            adapter.observe_server_text(
                r#"{"method":"item/completed","params":{"threadId":"target","item":{"type":"collabAgentToolCall","receiverThreadIds":["receiver"],"agentsStates":{"receiver":{"status":"completed"}}}}}"#,
            );
            assert_eq!(adapter.state(), AgentState::Idle);
            adapter.observe_server_text(later);
            assert_eq!(adapter.state(), AgentState::Unknown);
        }
    }

    #[test]
    fn value_observation_keeps_state_with_deep_unknown_value() {
        let mut adapter = Codex::new(Vec::new());
        adapter.observe_client(&json!({"id": 1, "method": "thread/start", "params": {}}));
        let mut ignored = Value::Bool(true);
        for _ in 0..200 {
            ignored = Value::Array(vec![ignored]);
        }
        let mut response = json!({
            "id": 1,
            "result": {
                "cwd": "/tmp",
                "thread": {
                    "id": "target",
                    "status": {"type": "idle"},
                    "turns": [1]
                }
            }
        });
        response
            .as_object_mut()
            .expect("response object")
            .insert("ignored".into(), ignored);
        adapter.observe_server(&response);
        assert_eq!(adapter.state(), AgentState::Idle);
    }
    #[test]
    fn invalid_ignored_bodies_invalidate_actual_state() {
        const DEPTH_127: &str = concat!(
            r#"{"ignored":"#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[[["#,
            r#"[[[[[[[[[[[[[[["#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]]"#,
            r#"]]]]]]]]]]]]]]]"#,
        );
        for ignored_body in [r#"{"ignored":"\uD800"}"#, DEPTH_127] {
            let mut adapter = Codex::new(Vec::new());
            let mut request: tungstenite::Utf8Bytes =
                r#"{"id":1,"method":"thread/start","params":{}}"#.into();
            assert!(!adapter.prepare_client_text(&mut request));
            adapter.observe_server_text(
                r#"{"id":1,"result":{"cwd":"/tmp","thread":{"id":"target","status":{"type":"idle"},"turns":[1]}}}"#,
            );
            assert_eq!(adapter.state(), AgentState::Idle);
            adapter.observe_server_text(ignored_body);
            assert_eq!(adapter.state(), AgentState::Unknown, "{ignored_body}");
        }
    }
}
