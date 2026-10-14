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
                    let id = args
                        .get(index + 1)
                        .ok_or("resume requires an explicit session ID")?;
                    if id.to_string_lossy().starts_with('-') {
                        return Err("resume requires an explicit session ID".into());
                    }
                    index += 2;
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
    let mut rpc = |id: u64, method: &str, params: Value| -> Result<Value> {
        socket.send(Message::Text(
            serde_json::json!({"id": id, "method": method, "params": params})
                .to_string()
                .into(),
        ))?;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if std::time::Instant::now() >= deadline {
                return Err("Codex configuration check timed out".into());
            }
            if let Message::Text(text) = socket.read()? {
                let response: Value = serde_json::from_str(text.as_str())?;
                if response["id"] == id {
                    if response.get("error").is_some() {
                        return Err(
                            format!("Codex rejected configuration check for {method}").into()
                        );
                    }
                    if method == "initialize" {
                        socket.send(Message::Text(
                            serde_json::json!({"method": "initialized"})
                                .to_string()
                                .into(),
                        ))?;
                    }
                    return Ok(response["result"].clone());
                }
            }
        }
    };
    rpc(
        1,
        "initialize",
        serde_json::json!({"clientInfo": {"name": "agent-idle", "version": env!("CARGO_PKG_VERSION")}}),
    )?;
    let response = rpc(
        2,
        "config/read",
        serde_json::json!({"cwd": cwd, "includeLayers": false}),
    )?;
    let config = &response["config"];
    if config["workspace_roots"]
        .as_array()
        .is_some_and(|roots| roots.len() > 1)
    {
        return Err("multiple workspace roots are not supported by this Codex transport; use the normal codex command".into());
    }
    let _ = socket.close(None);
    Ok(config["default_permissions"].as_str().map(str::to_owned))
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
    fn status(value: &Value) -> AgentState {
        match value.get("type").and_then(Value::as_str) {
            Some("idle") => AgentState::Idle,
            Some("active") => AgentState::Busy,
            _ => AgentState::Unknown,
        }
    }
}

fn request_id(value: &Value) -> Option<String> {
    value.get("id").map(Value::to_string)
}

fn auxiliary_request(value: &Value) -> bool {
    value["params"]["ephemeral"].as_bool() == Some(true)
        && value["params"]["threadSource"]
            .as_str()
            .is_some_and(|source| source != "user")
}

impl AgentAdapter for Codex {
    fn prepare_client(&mut self, message: &mut Value) -> bool {
        // Hidden feature threads must retain their own restricted permission choice.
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
            // Remote TUI mode omits the normal local client's selected named profile.
            message["params"]["permissions"] = Value::String(profile.clone());
            message["params"]["sandbox"] = Value::Null;
            return true;
        }
        false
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
        // Empty Codex conversations have an ID before they have a resumable rollout.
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
        let method = message["method"].as_str().unwrap_or("");
        if let Some(id) = request_id(message) {
            if message.get("method").is_none() {
                self.requests.remove(&id);
            }
            if matches!(method, "thread/start" | "thread/resume" | "thread/fork") {
                self.selections += 1;
                if self.pending.len() >= 512 {
                    self.fault = true;
                    return;
                }
                let pending = if auxiliary_request(message) {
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
            if let Some(id) = message["params"]["threadId"].as_str() {
                if self.knows(id) {
                    self.states.insert(id.into(), AgentState::Busy);
                }
            }
        }
    }
    fn observe_server(&mut self, message: &Value) {
        if let Some(id) = request_id(message).filter(|_| message.get("method").is_none()) {
            if let Some(pending) = self.pending.remove(&id) {
                self.selections = self.selections.saturating_sub(1);
                let result = &message["result"];
                let thread = &result["thread"];
                if matches!(pending, PendingThread::Auxiliary) {
                    if let Some(id) = thread["id"].as_str() {
                        if self.states.len() >= 512 {
                            self.fault = true;
                        } else {
                            self.states
                                .insert(id.into(), Self::status(&thread["status"]));
                        }
                    }
                    return;
                }
                self.effective_permissions = result["activePermissionProfile"]["id"]
                    .as_str()
                    .map(str::to_owned);
                self.network_access = result["sandbox"]["networkAccess"].as_bool();
                self.workspace_count = result["runtimeWorkspaceRoots"]
                    .as_array()
                    .map_or(0, Vec::len);
                if thread["ephemeral"].as_bool() == Some(true)
                    || thread["parentThreadId"].is_string()
                {
                    // Side chats and subagent navigation are not unambiguous root selection.
                    self.fault = true;
                    return;
                }
                if let (Some(id), Some(cwd)) = (
                    thread["id"].as_str(),
                    result["cwd"].as_str().or_else(|| thread["cwd"].as_str()),
                ) {
                    self.states
                        .insert(id.into(), Self::status(&thread["status"]));
                    self.target = Some(ResumeTarget {
                        session_id: id.into(),
                        cwd: cwd.into(),
                    });
                    self.persisted = matches!(pending, PendingThread::User { resumed: true })
                        || thread["path"]
                            .as_str()
                            .is_some_and(|path| std::path::Path::new(path).is_file())
                        || thread["turns"]
                            .as_array()
                            .is_some_and(|turns| !turns.is_empty());
                } else {
                    self.fault = true;
                }
            }
        }
        let method = message["method"].as_str().unwrap_or("");
        let params = &message["params"];
        let thread_id = params["threadId"].as_str();
        if method == "thread/started" {
            let thread = &params["thread"];
            if thread["parentThreadId"]
                .as_str()
                .is_some_and(|parent| self.knows(parent))
            {
                if let Some(id) = thread["id"].as_str() {
                    if self.states.len() >= 512 {
                        self.fault = true;
                        return;
                    }
                    self.states
                        .insert(id.into(), Self::status(&thread["status"]));
                }
            }
        }
        if !thread_id.is_some_and(|id| self.knows(id)) {
            return;
        }
        let id = thread_id.unwrap();
        match method {
            "thread/status/changed" => {
                if params["status"]["type"] == "notLoaded"
                    && self
                        .target
                        .as_ref()
                        .is_some_and(|target| target.session_id != id)
                {
                    self.states.remove(id);
                } else {
                    self.states
                        .insert(id.into(), Self::status(&params["status"]));
                }
            }
            "turn/started" => {
                self.states.insert(id.into(), AgentState::Busy);
            }
            "turn/completed" => {
                // Paginated history is saved in Codex's store, not necessarily a JSONL file.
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
            "item/started" if params["item"]["type"] == "commandExecution" => {
                if let Some(item) = params["item"]["id"].as_str() {
                    self.commands.insert(item.into());
                }
            }
            "item/completed" => {
                let item = &params["item"];
                if item["type"] != "commandExecution"
                    || item["exitCode"].is_number()
                    || matches!(item["status"].as_str(), Some("failed" | "declined"))
                {
                    if let Some(id) = item["id"].as_str() {
                        self.commands.remove(id);
                    }
                }
            }
            "serverRequest/resolved" => {
                if let Some(id) = params.get("requestId") {
                    self.requests.remove(&id.to_string());
                }
            }
            _ => {}
        }
        if matches!(method, "item/started" | "item/completed")
            && params["item"]["type"] == "collabAgentToolCall"
        {
            let item = &params["item"];
            if let Some(receivers) = item["receiverThreadIds"].as_array() {
                for receiver in receivers.iter().filter_map(Value::as_str) {
                    let state = match item["agentsStates"][receiver]["status"].as_str() {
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
                    self.states.insert(receiver.into(), state);
                }
            }
        }
        if message.get("id").is_some() && message.get("method").is_some() {
            self.requests.insert(message["id"].to_string());
        }
        if self.requests.len() > 512 || self.commands.len() > 512 {
            self.fault = true;
        }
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
}
