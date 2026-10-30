use super::{
    AgentDriver, AgentRuntime, AgentSpec, AgentState, ManagedLaunch, PollFd, ResumeTarget,
    ShutdownAction,
};
use crate::Result;
use serde_json::{Map, Value};
use std::{
    ffi::OsString,
    io::Read,
    os::{fd::AsRawFd, unix::net::UnixDatagram},
    path::PathBuf,
    time::{Duration, Instant, SystemTime},
};
use tempfile::TempDir;

const PROTOCOL_VERSION: u64 = 1;
const RELAY_ARG: &str = "__claude-hook";
const SOCKET_ENV: &str = "PISOLINO_CLAUDE_SOCKET";
const AUTH_ENV: &str = "PISOLINO_CLAUDE_AUTH";
const SHUTDOWN_INPUT: &[u8] = b"\x03";
pub(crate) const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
const SHUTDOWN_INTERVAL: Duration = Duration::from_millis(250);
const QUIESCENCE: Duration = Duration::from_secs(10);
const MAX_DATAGRAM: usize = 16 * 1024;

const NAME: &str = "claude";
pub const SPEC: AgentSpec = AgentSpec {
    name: NAME,
    build: |args, stdin_is_tty| Ok(Box::new(Driver::new(args, stdin_is_tty)?)),
};

// Only a turn boundary is needed, so per-tool and compaction events stay out.
const HOOK_EVENTS: &[&str] = &[
    "SessionStart",
    "UserPromptSubmit",
    "Stop",
    "StopFailure",
    "SessionEnd",
    "Notification",
];

fn string_field(object: &Map<String, Value>, key: &str) -> Value {
    object
        .get(key)
        .and_then(Value::as_str)
        .map_or(Value::Null, Value::from)
}

fn count_field(object: &Map<String, Value>, key: &str) -> Value {
    object
        .get(key)
        .and_then(Value::as_array)
        .map_or(Value::Null, |items| Value::from(items.len() as u64))
}

// Hook payloads carry prompts and tool output; the supervisor only needs ids and counts.
pub(crate) fn reduce(stdin: &[u8], auth: &str) -> Option<Vec<u8>> {
    let value: Value = serde_json::from_slice(stdin).ok()?;
    let object = value.as_object()?;
    if object.contains_key("agent_id") {
        return None;
    }
    let session_id = object
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())?;
    let event = object.get("hook_event_name").and_then(Value::as_str)?;
    if !HOOK_EVENTS.contains(&event) {
        return None;
    }
    let record = serde_json::json!({
        "version": PROTOCOL_VERSION,
        "auth": auth,
        "event": event,
        "session_id": session_id,
        "transcript_path": string_field(object, "transcript_path"),
        "prompt_id": string_field(object, "prompt_id"),
        "source": string_field(object, "source"),
        "reason": string_field(object, "reason"),
        "notification_type": string_field(object, "notification_type"),
        "background_tasks": count_field(object, "background_tasks"),
        "session_crons": count_field(object, "session_crons"),
    });
    serde_json::to_vec(&record).ok()
}

// Claude reports hook failures in its UI and treats exit 2 as a block, so the relay
// stays silent and successful on every failure path.
pub fn relay_main() -> Result<()> {
    let (Ok(socket_path), Ok(auth)) = (std::env::var(SOCKET_ENV), std::env::var(AUTH_ENV)) else {
        return Ok(());
    };
    let mut input = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut input);
    let Some(bytes) = reduce(&input, &auth) else {
        return Ok(());
    };
    let Ok(datagram) = UnixDatagram::unbound() else {
        return Ok(());
    };
    let _ = datagram.set_write_timeout(Some(Duration::from_secs(1)));
    let _ = datagram.send_to(&bytes, socket_path);
    Ok(())
}

#[derive(Clone, Debug)]
struct Identity {
    session_id: String,
    transcript_path: Option<PathBuf>,
}

pub(crate) struct ClaudeState {
    expected_auth: String,
    launch_cwd: PathBuf,
    identity: Option<Identity>,
    turn_active: bool,
    completed_turn: bool,
    background_blocked: bool,
    ended: bool,
    last_prompt_id: Option<String>,
    target: Option<ResumeTarget>,
}

impl ClaudeState {
    pub(crate) fn new(expected_auth: String, launch_cwd: PathBuf) -> Self {
        Self {
            expected_auth,
            launch_cwd,
            identity: None,
            turn_active: false,
            completed_turn: false,
            background_blocked: false,
            ended: false,
            last_prompt_id: None,
            target: None,
        }
    }

    fn reset_flags(&mut self) {
        self.turn_active = false;
        self.completed_turn = false;
        self.background_blocked = false;
        self.ended = false;
        self.last_prompt_id = None;
    }

    fn prompt_matches(&self, prompt_id: Option<&str>) -> bool {
        // Fail closed: a turn is only ended by the event for its own prompt.
        matches!(
            (prompt_id, self.last_prompt_id.as_deref()),
            (Some(current), Some(last)) if current == last
        )
    }

    pub(crate) fn observe(&mut self, datagram: &[u8]) {
        let Ok(value) = serde_json::from_slice::<Value>(datagram) else {
            return;
        };
        let Some(object) = value.as_object() else {
            return;
        };
        if object.get("version").and_then(Value::as_u64) != Some(PROTOCOL_VERSION) {
            return;
        }
        if object.get("auth").and_then(Value::as_str) != Some(self.expected_auth.as_str()) {
            return;
        }
        let Some(session_id) = object
            .get("session_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        else {
            return;
        };
        let Some(event) = object.get("event").and_then(Value::as_str) else {
            return;
        };
        if !HOOK_EVENTS.contains(&event) {
            return;
        }
        let source = object.get("source").and_then(Value::as_str);
        let reason = object.get("reason").and_then(Value::as_str);
        let prompt_id = object.get("prompt_id").and_then(Value::as_str);

        if self
            .identity
            .as_ref()
            .map(|identity| identity.session_id.as_str())
            != Some(session_id)
        {
            // A confirmed target is replaced only by an explicit fork switch
            // while no turn is running. Without an identity, only a session
            // start or a new prompt may adopt one; late events from the old
            // session are ignored.
            let fork_switch =
                event == "SessionStart" && source == Some("fork") && !self.turn_active;
            let may_adopt =
                self.identity.is_none() && matches!(event, "SessionStart" | "UserPromptSubmit");
            if !fork_switch && !may_adopt {
                return;
            }
            self.reset_flags();
            self.identity = Some(Identity {
                session_id: session_id.to_owned(),
                transcript_path: object
                    .get("transcript_path")
                    .and_then(Value::as_str)
                    .map(PathBuf::from),
            });
        }

        let mut ended_without_session_start = false;
        match event {
            "SessionStart" => {
                // A late start must not mark a running turn idle.
                if source != Some("compact") && !self.turn_active {
                    self.reset_flags();
                    self.completed_turn = matches!(source, Some("resume") | Some("fork"));
                }
            }
            "UserPromptSubmit" => {
                self.turn_active = true;
                // A new prompt invalidates the previous turn's proof.
                self.completed_turn = false;
                self.background_blocked = false;
                self.last_prompt_id = prompt_id.map(str::to_owned);
            }
            "Stop" => {
                // A Stop for another prompt must not end the active turn.
                if self.prompt_matches(prompt_id) {
                    self.turn_active = false;
                    self.completed_turn = true;
                    let background = object.get("background_tasks").and_then(Value::as_u64);
                    let crons = object.get("session_crons").and_then(Value::as_u64);
                    self.background_blocked = background != Some(0) || crons != Some(0);
                }
            }
            "StopFailure" => {
                if self.prompt_matches(prompt_id) {
                    self.turn_active = false;
                    // A failed turn is not saved history; block until a later Stop.
                    self.completed_turn = false;
                }
            }
            "Notification" => {
                // idle_prompt repeats after a completed turn but never proves one.
                // It may only clear the active flag for the prompt it names.
                if object.get("notification_type").and_then(Value::as_str) == Some("idle_prompt")
                    && self.last_prompt_id.is_some()
                    && prompt_id == self.last_prompt_id.as_deref()
                {
                    self.turn_active = false;
                }
            }
            "SessionEnd" => {
                if matches!(reason, Some("clear") | Some("resume")) {
                    self.identity = None;
                    self.reset_flags();
                    self.target = None;
                } else {
                    self.ended = true;
                    ended_without_session_start = true;
                }
            }
            _ => return,
        }

        // The supervisor's launch cwd, not the hook's cwd, which drifts with `cd`.
        if !ended_without_session_start {
            self.target = if self.state() == AgentState::Idle {
                self.identity.as_ref().map(|identity| ResumeTarget {
                    session_id: identity.session_id.clone(),
                    cwd: self.launch_cwd.clone(),
                })
            } else {
                None
            };
        }
    }

    pub(crate) fn state(&self) -> AgentState {
        if self.ended || self.identity.is_none() {
            AgentState::Unknown
        } else if self.turn_active {
            AgentState::Busy
        } else if !self.completed_turn {
            AgentState::Unknown
        } else if self.background_blocked {
            AgentState::Busy
        } else {
            AgentState::Idle
        }
    }

    pub(crate) fn resume_target(&self) -> Option<&ResumeTarget> {
        self.target.as_ref()
    }

    pub(crate) fn resume_identity(&self) -> Option<&str> {
        self.target
            .as_ref()
            .map(|target| target.session_id.as_str())
    }
}

pub struct ClaudeRuntime {
    _socket_directory: TempDir,
    pub(crate) socket: UnixDatagram,
    fds: [PollFd; 1],
    state: ClaudeState,
    persistent: Vec<OsString>,
    replayable: bool,
    pub(crate) shutdown_started: Option<Instant>,
    pub(crate) next_shutdown: Instant,
}

impl ClaudeRuntime {
    pub(crate) fn new(
        socket_directory: TempDir,
        socket: UnixDatagram,
        auth: String,
        launch_cwd: PathBuf,
        persistent: Vec<OsString>,
        replayable: bool,
    ) -> Self {
        let fds = [PollFd {
            fd: socket.as_raw_fd(),
            events: libc::POLLIN,
        }];
        Self {
            _socket_directory: socket_directory,
            socket,
            fds,
            state: ClaudeState::new(auth, launch_cwd),
            persistent,
            replayable,
            shutdown_started: None,
            next_shutdown: Instant::now(),
        }
    }
}

impl AgentRuntime for ClaudeRuntime {
    fn fds(&self) -> &[PollFd] {
        &self.fds
    }

    fn pump(&mut self, _revents: &[i16]) -> Result<()> {
        let mut buffer = [0u8; MAX_DATAGRAM];
        loop {
            match self.socket.recv(&mut buffer) {
                Ok(n) => self.state.observe(&buffer[..n]),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        Ok(())
    }

    fn state(&self) -> AgentState {
        self.state.state()
    }

    fn resume_target(&self) -> Option<&ResumeTarget> {
        self.state.resume_target()
    }

    fn resume_identity(&self) -> Option<&str> {
        self.state.resume_identity()
    }

    fn resume_args(&self) -> Result<Vec<OsString>> {
        let Some(target) = self.state.resume_target() else {
            return Err("no exact Claude resume target is available".into());
        };
        if !self.replayable {
            return Err(
                "Claude launch contains an ambiguous option; hibernation is disabled".into(),
            );
        }
        let mut args = vec![
            OsString::from("--resume"),
            OsString::from(&target.session_id),
        ];
        args.extend(self.persistent.iter().cloned());
        Ok(args)
    }

    fn diagnostics(&self) -> String {
        format!(
            "Claude state={:?} identity={:?} turn={} completed={} background={} ended={}",
            self.state.state(),
            self.state
                .identity
                .as_ref()
                .map(|identity| identity.session_id.as_str()),
            self.state.turn_active,
            self.state.completed_turn,
            self.state.background_blocked,
            self.state.ended,
        )
    }

    fn request_shutdown(&mut self) -> Result<ShutdownAction> {
        if self.shutdown_started.is_some() {
            return Ok(ShutdownAction::WaitForChild);
        }
        if !self.replayable
            || self.state.state() != AgentState::Idle
            || self.state.resume_target().is_none()
        {
            return Ok(ShutdownAction::Noop);
        }
        // Hook payloads are not proof the transcript is flushed; a still transcript is.
        // A `/resume` into a session from another worktree reports a path under the
        // current project directory, where the file does not exist.
        let Some(identity) = self.state.identity.as_ref() else {
            return Ok(ShutdownAction::Noop);
        };
        let transcript = match identity.transcript_path.as_deref() {
            Some(path) if path.is_file() => path.to_path_buf(),
            _ => match transcript_root()
                .and_then(|root| locate_transcript(&root, &identity.session_id))
            {
                Some(path) => path,
                None => return Ok(ShutdownAction::Noop),
            },
        };
        let Ok(metadata) = std::fs::metadata(&transcript) else {
            return Ok(ShutdownAction::Noop);
        };
        if metadata.len() == 0 {
            return Ok(ShutdownAction::Noop);
        }
        let settled = metadata.modified().is_ok_and(|modified| {
            SystemTime::now()
                .duration_since(modified)
                .is_ok_and(|age| age >= QUIESCENCE)
        });
        if !settled {
            return Ok(ShutdownAction::Noop);
        }
        let now = Instant::now();
        self.shutdown_started = Some(now);
        self.next_shutdown = now + SHUTDOWN_INTERVAL;
        Ok(ShutdownAction::SendPty(SHUTDOWN_INPUT))
    }

    fn cancel_shutdown(&mut self) -> Result<()> {
        self.shutdown_started = None;
        Ok(())
    }

    fn accepts_interrupt_exit(&self, status: &std::process::ExitStatus) -> bool {
        // Claude reports the conventional interrupt code when Ctrl-C reaches it
        // before its TUI enables raw mode. The supervisor accepts it only after
        // a recent user Ctrl-C or a requested shutdown.
        status.code() == Some(130)
    }

    fn shutdown_pending(&self) -> bool {
        self.shutdown_started.is_some()
    }

    fn shutdown_tick(&mut self) -> Result<Option<&'static [u8]>> {
        let Some(started) = self.shutdown_started else {
            return Ok(None);
        };
        let now = Instant::now();
        if now.duration_since(started) > SHUTDOWN_TIMEOUT {
            return Err(
                "Claude did not exit normally within five seconds; automatic resume cancelled"
                    .into(),
            );
        }
        if now >= self.next_shutdown {
            self.next_shutdown = now + SHUTDOWN_INTERVAL;
            return Ok(Some(SHUTDOWN_INPUT));
        }
        Ok(None)
    }
}

// One separate-token value, replayed.
const STRING_OPTIONS: &[&str] = &[
    "--agent",
    "--agents",
    "--append-system-prompt",
    "--append-system-prompt-file",
    "--autocompact",
    "--debug-file",
    "--effort",
    "--fallback-model",
    "--model",
    "--permission-mode",
    "--plugin-dir",
    "--plugin-url",
    "--remote-control-session-name-prefix",
    "--setting-sources",
    "--settings",
    "--system-prompt",
    "--system-prompt-file",
    "--system-prompt-snapshot",
    "--teammate-mode",
    "--advisor",
];

// Every following non-dash token belongs to the option, replayed.
const VARIADIC_OPTIONS: &[&str] = &[
    "--add-dir",
    "--allowedTools",
    "--allowed-tools",
    "--disallowedTools",
    "--disallowed-tools",
    "--mcp-config",
    "--tools",
    "--betas",
    "--file",
    "--channels",
    "--dangerously-load-development-channels",
];

// No value, replayed.
const VALUELESS_OPTIONS: &[&str] = &[
    "--allow-dangerously-skip-permissions",
    "--dangerously-skip-permissions",
    "--ax-screen-reader",
    "--bare",
    "--brief",
    "--chrome",
    "--no-chrome",
    "--disable-slash-commands",
    "--exclude-dynamic-system-prompt-sections",
    "--ide",
    "--restricted",
    "--safe-mode",
    "--strict-mcp-config",
    "--verbose",
];

// A following token is a value only when it is non-empty and not dash-led.
const OPTIONAL_OPTIONS: &[&str] = &["--debug", "-d"];

// Session selection is never replayed.
const ONE_SHOT_VALUE_OPTIONS: &[&str] = &[
    "--resume",
    "-r",
    "--session-id",
    "--from-pr",
    "--name",
    "-n",
];

const ONE_SHOT_FLAGS: &[&str] = &["--continue", "-c", "--fork-session"];

// The session cwd or connection cannot be reproduced, so hibernation is disabled.
const NON_REPLAYABLE: &[&str] = &[
    "--worktree",
    "-w",
    "--environment",
    "--remote-control",
    "--rc",
    "--channels",
    "--dangerously-load-development-channels",
];

const DIRECT_OPTIONS: &[&str] = &[
    "-p",
    "--print",
    "-h",
    "--help",
    "-v",
    "--version",
    "--bg",
    "--background",
    "--cloud",
    "--remote",
    "--teleport",
    "--desktop",
    "--tmux",
    "--init-only",
    "--exec",
];

const SUBCOMMANDS: &[&str] = &[
    "agents",
    "attach",
    "auth",
    "auto-mode",
    "daemon",
    "doctor",
    "gateway",
    "import",
    "install",
    "logs",
    "mcp",
    "plugin",
    "plugins",
    "purge",
    "remote-control",
    "respawn",
    "rm",
    "self-hosted-runner",
    "setup-token",
    "stop",
    "kill",
    "ultrareview",
    "update",
    "upgrade",
    "help",
];

fn long_option_name(value: &str) -> &str {
    if value.starts_with("--") {
        value.split_once('=').map_or(value, |(name, _)| name)
    } else {
        value
    }
}

fn inline_value(value: &str) -> Option<&str> {
    value
        .starts_with("--")
        .then(|| value.split_once('=').map(|(_, value)| value))
        .flatten()
}

fn is_option(value: &OsString) -> bool {
    value.to_str().is_some_and(|value| value.starts_with('-'))
}

fn in_table(table: &[&str], value: &str) -> bool {
    table.contains(&value)
}

fn optional_value(next: Option<&OsString>) -> bool {
    next.is_some_and(|value| !is_option(value) && !value.is_empty())
}

fn consumes_value(name: &str, raw: &str, next: Option<&OsString>) -> bool {
    if inline_value(raw).is_some() {
        return false;
    }
    if in_table(VALUELESS_OPTIONS, name) || in_table(ONE_SHOT_FLAGS, name) {
        return false;
    }
    if in_table(STRING_OPTIONS, name) || in_table(VARIADIC_OPTIONS, name) {
        return next.is_some();
    }
    if in_table(ONE_SHOT_VALUE_OPTIONS, name) {
        return if matches!(name, "--resume" | "-r" | "--from-pr") {
            optional_value(next)
        } else {
            next.is_some()
        };
    }
    if in_table(OPTIONAL_OPTIONS, name) || in_table(NON_REPLAYABLE, name) {
        return optional_value(next);
    }
    false
}

fn passthrough(args: &[OsString], stdin_is_tty: bool) -> bool {
    if !stdin_is_tty {
        return true;
    }
    let mut index = 0;
    let mut saw_positional = false;
    while index < args.len() {
        let Some(value) = args[index].to_str() else {
            saw_positional = true;
            index += 1;
            continue;
        };
        if value == "--" {
            break;
        }
        let name = long_option_name(value);
        if in_table(DIRECT_OPTIONS, name) {
            return true;
        }
        if value.starts_with('-') {
            if in_table(VARIADIC_OPTIONS, name) && inline_value(value).is_none() {
                // A variadic option owns every following non-option token, so a
                // subcommand name there is a value, not a command.
                index += 1;
                while index < args.len() && !is_option(&args[index]) {
                    index += 1;
                }
                continue;
            }
            index += if consumes_value(name, value, args.get(index + 1)) {
                2
            } else {
                1
            };
            continue;
        }
        if !saw_positional && in_table(SUBCOMMANDS, value) {
            return true;
        }
        saw_positional = true;
        index += 1;
    }
    false
}

#[derive(Debug)]
pub(crate) struct Launch {
    initial: Vec<OsString>,
    pub(crate) persistent: Vec<OsString>,
    pub(crate) passthrough: bool,
    pub(crate) replayable: bool,
    pub(crate) has_settings: bool,
}

impl Launch {
    pub(crate) fn parse(args: &[OsString], stdin_is_tty: bool) -> Result<Self> {
        if passthrough(args, stdin_is_tty) {
            return Ok(Self {
                initial: args.to_vec(),
                persistent: Vec::new(),
                passthrough: true,
                replayable: true,
                has_settings: false,
            });
        }
        let mut persistent = Vec::new();
        let mut replayable = true;
        let mut has_settings = false;
        let mut index = 0;
        while index < args.len() {
            let arg = &args[index];
            let Some(value) = arg.to_str() else {
                index += 1;
                continue;
            };
            if value == "--" {
                break;
            }
            let name = long_option_name(value);
            if name == "--settings" {
                has_settings = true;
            }
            let consumed = consumes_value(name, value, args.get(index + 1));
            if in_table(ONE_SHOT_VALUE_OPTIONS, name) || in_table(ONE_SHOT_FLAGS, name) {
                index += if consumed { 2 } else { 1 };
                continue;
            }
            if !value.starts_with('-') {
                index += 1;
                continue;
            }
            if in_table(NON_REPLAYABLE, name) {
                replayable = false;
            }
            if in_table(VARIADIC_OPTIONS, name) {
                persistent.push(arg.clone());
                index += 1;
                // Commander does not enter variadic capture after an inline value;
                // following tokens are prompts and must never be replayed.
                if inline_value(value).is_none() {
                    while index < args.len() && !is_option(&args[index]) {
                        persistent.push(args[index].clone());
                        index += 1;
                    }
                }
            } else if in_table(STRING_OPTIONS, name)
                || in_table(VALUELESS_OPTIONS, name)
                || in_table(OPTIONAL_OPTIONS, name)
                || in_table(NON_REPLAYABLE, name)
            {
                persistent.push(arg.clone());
                if consumed {
                    persistent.push(args[index + 1].clone());
                    index += 2;
                } else {
                    index += 1;
                }
            } else {
                // Unknown arity: the launch is supervised but cannot be replayed.
                if !value.starts_with("--")
                    || (!value.contains('=')
                        && args.get(index + 1).is_some_and(|next| !is_option(next)))
                {
                    replayable = false;
                }
                persistent.push(arg.clone());
                index += 1;
            }
        }
        Ok(Self {
            initial: args.to_vec(),
            persistent,
            passthrough: false,
            replayable,
            has_settings,
        })
    }
}

fn launch_auth() -> Result<String> {
    let mut file = std::fs::File::open("/dev/urandom")?;
    let mut bytes = [0u8; 32];
    file.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(crate) fn quote_exe(exe: &str) -> String {
    format!("'{}' {RELAY_ARG}", exe.replace('\'', "'\\''"))
}

// Claude keeps each conversation under the project directory it started in, so a
// `/resume` from another worktree reports a path that does not exist.
fn transcript_root() -> Option<std::path::PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".claude"))
        })
}

pub(crate) fn locate_transcript(
    root: &std::path::Path,
    session_id: &str,
) -> Option<std::path::PathBuf> {
    let name = format!("{session_id}.jsonl");
    let projects = root.join("projects");
    std::fs::read_dir(projects)
        .ok()?
        .flatten()
        .map(|entry| entry.path().join(&name))
        .find(|candidate| candidate.is_file())
}

pub(crate) fn relay_path(exe: &str) -> (&str, bool) {
    // Strip the suffix only when the original path still exists.
    let path = exe
        .strip_suffix(" (deleted)")
        .filter(|path| std::path::Path::new(path).exists())
        .unwrap_or(exe);
    (path, std::path::Path::new(path).exists())
}

fn hook_command() -> Result<(String, bool)> {
    let exe = std::env::current_exe()?;
    let text = exe.to_string_lossy();
    let (path, exists) = relay_path(&text);
    if !exists {
        crate::debug::emit(&format!("hook relay path is not usable: {path}"));
    }
    Ok((quote_exe(path), exists))
}

fn settings_json(command: &str) -> Result<String> {
    let entry = || {
        serde_json::json!([{
            "hooks": [{"type": "command", "command": command}]
        }])
    };
    let mut hooks = Map::new();
    for event in HOOK_EVENTS.iter().filter(|event| **event != "Notification") {
        hooks.insert((*event).to_owned(), entry());
    }
    hooks.insert(
        "Notification".to_owned(),
        serde_json::json!([{
            "matcher": "idle_prompt",
            "hooks": [{"type": "command", "command": command}]
        }]),
    );
    Ok(serde_json::to_string(&serde_json::json!({"hooks": hooks}))?)
}

pub struct Driver {
    launch: Launch,
    raw: Vec<OsString>,
    cwd: PathBuf,
    relay_command: String,
}

impl Driver {
    pub fn new(args: &[OsString], stdin_is_tty: bool) -> Result<Self> {
        let mut launch = Launch::parse(args, stdin_is_tty)?;
        let (relay_command, relay_ready) = if launch.passthrough {
            (String::new(), true)
        } else {
            hook_command()?
        };
        if !relay_ready {
            launch.replayable = false;
        }
        Ok(Self {
            launch,
            raw: args.to_vec(),
            cwd: std::env::current_dir()?,
            relay_command,
        })
    }
}

impl AgentDriver for Driver {
    fn program(&self) -> &'static str {
        NAME
    }

    fn label(&self) -> &'static str {
        "Claude"
    }

    fn initial_args(&mut self) -> Vec<OsString> {
        std::mem::take(&mut self.launch.initial)
    }

    fn final_exit_hint(&self, args: &[OsString]) -> String {
        format!(
            "Resume this session with\n{}",
            crate::supervisor::manual_command(NAME, args)
        )
    }

    fn launch(&mut self, args: &[OsString]) -> Result<ManagedLaunch> {
        let socket_directory = tempfile::Builder::new()
            .prefix("pisolino-claude-")
            .tempdir()?;
        let socket_path = socket_directory.path().join("hook.sock");
        let socket = UnixDatagram::bind(&socket_path)?;
        socket.set_nonblocking(true)?;
        let auth = launch_auth()?;
        let mut connected = args.to_vec();
        // A user --settings value replaces ours, so injecting would silently drop
        // every event; such a launch stays supervised and never hibernates.
        if !self.launch.has_settings {
            let settings = settings_json(&self.relay_command)?;
            let values: [OsString; 2] = ["--settings".into(), settings.into()];
            if let Some(index) = connected.iter().position(|arg| arg == "--") {
                connected.splice(index..index, values);
            } else {
                connected.extend(values);
            }
        }
        let env = vec![
            (OsString::from(SOCKET_ENV), socket_path.into_os_string()),
            (OsString::from(AUTH_ENV), OsString::from(&auth)),
        ];
        let runtime = ClaudeRuntime::new(
            socket_directory,
            socket,
            auth,
            self.cwd.clone(),
            self.launch.persistent.clone(),
            self.launch.replayable,
        );
        Ok(ManagedLaunch {
            args: connected,
            env,
            runtime: Box::new(runtime),
        })
    }

    fn prepare(&mut self, _args: &[OsString]) -> Result<()> {
        Ok(())
    }

    fn passthrough_args(&self) -> Option<&[OsString]> {
        self.launch.passthrough.then_some(self.raw.as_slice())
    }

    fn passthrough_exec(&self) -> bool {
        self.launch.passthrough
    }
}
