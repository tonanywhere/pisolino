mod protocol;

use super::{
    codex_runtime::CodexRuntime, AgentDriver, AgentSpec, AgentState, ManagedLaunch, ResumeTarget,
};
use crate::{transport::Endpoint, Result};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    path::PathBuf,
};

const NAME: &str = "codex";
pub const SPEC: AgentSpec = AgentSpec {
    name: NAME,
    build: |args, _stdin_is_tty| Ok(Box::new(Driver::new(args)?)),
};

const NON_INTERACTIVE: &[&str] = &[
    "exec",
    "e",
    "review",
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
    "a",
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
const PERSISTENT_VALUE_OPTIONS: &[&str] = &[
    "-m",
    "--model",
    "-s",
    "--sandbox",
    "-a",
    "--ask-for-approval",
    "-p",
    "--profile",
    "-c",
    "--config",
    "--enable",
    "--disable",
    "--remote-auth-token-env",
    "--local-provider",
    "--add-dir",
];

const PERSISTENT_BOOLEAN_OPTIONS: &[&str] = &[
    "--no-alt-screen",
    "--approve-for-me",
    "--oss",
    "--strict-config",
    "--search",
    "--worktree",
    "--no-daemon",
    "--dangerously-bypass-approvals-and-sandbox",
    "--dangerously-bypass-hook-trust",
];

fn picker_boolean_option(command: &str, value: &str) -> bool {
    match command {
        "resume" => matches!(value, "--last" | "--all" | "--include-non-interactive"),
        "fork" => matches!(value, "--last" | "--all"),
        _ => false,
    }
}

fn attached_cwd(value: &str) -> Option<&str> {
    value
        .strip_prefix("-C=")
        .or_else(|| value.strip_prefix("--cd="))
        .or_else(|| value.strip_prefix("-C").filter(|path| !path.is_empty()))
}

/// `Some(name)` for an attached profile flag, `None` for any other token.
/// The inner `None` means the flag carries a name this driver cannot use.
fn attached_profile(value: &str) -> Option<Option<&str>> {
    let name = value
        .strip_prefix("--profile=")
        .or_else(|| value.strip_prefix("-p="))
        .or_else(|| {
            value
                .strip_prefix("-p")
                .filter(|name| !name.is_empty() && !name.starts_with('-'))
        })?;
    Some(profile_file_name(name).then_some(name))
}

/// A profile name is one file under CODEX_HOME: no separators, traversal, or
/// flag-like names.
fn profile_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\'])
        && !name.starts_with('-')
}

fn inline_option_value(value: &str, option: &str) -> bool {
    value
        .strip_prefix(option)
        .is_some_and(|suffix| suffix.starts_with('='))
}
fn image_option(value: &str) -> bool {
    value == "-i"
        || value == "--image"
        || value.starts_with("-i=")
        || value.starts_with("--image=")
        || (value.starts_with("-i") && value.len() > 2)
}

fn skip_image_values(args: &[OsString], index: usize) -> usize {
    let mut next = index + 1;
    while args
        .get(next)
        .and_then(|arg| arg.to_str())
        .is_some_and(|value| !value.starts_with('-'))
    {
        next += 1;
    }
    next
}

fn compact_option_value(value: &str) -> bool {
    ["-m", "-s", "-a", "-p", "-c"].iter().any(|option| {
        value
            .strip_prefix(option)
            .is_some_and(|rest| !rest.is_empty())
    })
}

fn non_interactive_command(args: &[OsString]) -> bool {
    let mut index = 0;
    while index < args.len() {
        let Some(value) = args[index].to_str() else {
            return false;
        };
        if value == "--" {
            return false;
        }
        if NON_INTERACTIVE.contains(&value) {
            return true;
        }
        if image_option(value) {
            index = skip_image_values(args, index);
            continue;
        }
        if matches!(value, "-C" | "--cd" | "--remote") || PERSISTENT_VALUE_OPTIONS.contains(&value)
        {
            index += 2;
            continue;
        }
        if attached_cwd(value).is_some()
            || compact_option_value(value)
            || PERSISTENT_VALUE_OPTIONS
                .iter()
                .any(|option| inline_option_value(value, option))
            || value.starts_with("--remote=")
        {
            index += 1;
            continue;
        }
        if PERSISTENT_BOOLEAN_OPTIONS.contains(&value) {
            index += 1;
            continue;
        }
        return false;
    }
    false
}

fn help_request(args: &[OsString]) -> bool {
    let mut index = 0;
    let mut command = None;
    while index < args.len() {
        let Some(value) = args[index].to_str() else {
            return false;
        };
        if value == "--" {
            return false;
        }
        if matches!(
            value,
            "--help" | "-help" | "-h" | "--version" | "-version" | "-V"
        ) {
            return true;
        }
        if image_option(value) {
            index = skip_image_values(args, index);
            continue;
        }
        if matches!(value, "-C" | "--cd" | "--remote") || PERSISTENT_VALUE_OPTIONS.contains(&value)
        {
            index += 2;
            continue;
        }
        if attached_cwd(value).is_some()
            || compact_option_value(value)
            || PERSISTENT_VALUE_OPTIONS
                .iter()
                .any(|option| inline_option_value(value, option))
            || value.starts_with("--remote=")
            || PERSISTENT_BOOLEAN_OPTIONS.contains(&value)
        {
            index += 1;
            continue;
        }
        if command.is_some_and(|name| picker_boolean_option(name, value)) {
            index += 1;
            continue;
        }
        if value.starts_with('-') {
            return false;
        }
        if command.is_none() {
            command = Some(value);
        }
        index += 1;
    }
    false
}

fn permission_config_override(value: &str) -> bool {
    let Some((key, _)) = value.split_once('=') else {
        return false;
    };
    key.trim().split('.').any(|part| {
        matches!(
            part.trim(),
            "sandbox_mode"
                | "sandbox_workspace_write"
                | "default_permissions"
                | "permissions"
                | "approval_policy"
                | "approvals_reviewer"
        )
    })
}

#[derive(Debug)]
pub struct Launch {
    pub initial: Vec<OsString>,
    pub persistent: Vec<OsString>,
    /// `-p/--profile`: Codex's own config layer, served by the app server.
    pub profile: Option<String>,
    pub cwd: PathBuf,
    pub raw: Vec<OsString>,
    pub passthrough: bool,
}

pub struct Driver {
    launch: Launch,
    home: PathBuf,
    upstream: PathBuf,
    profile_server: Option<ProfileServer>,
    permissions: Option<String>,
    workspace_count: usize,
}

/// An app server started for one Codex profile. Codex applies `-p` on the
/// client only, and a remote session is served with the daemon's provider, so
/// a profile launch gets its own server carrying the profile's values.
struct ProfileServer {
    name: String,
    overrides: Vec<String>,
    socket: PathBuf,
    child: std::process::Child,
    _directory: tempfile::TempDir,
}

impl Driver {
    /// A profile launch is served by its own app server; everything else keeps
    /// using the shared daemon.
    fn upstream_for(&mut self, launch: &Launch) -> Result<PathBuf> {
        if let Some(name) = launch.profile.as_deref() {
            let path = self.home.join(format!("{name}.config.toml"));
            match std::fs::read_to_string(&path) {
                Ok(text) => match profile_overrides(&text) {
                    Some(overrides) => return self.profile_server(name, &overrides),
                    None => {
                        self.stop_profile_server();
                        crate::debug::emit(&format!(
                            "profile {name}: needs Codex's own layering; using the shared server"
                        ));
                    }
                },
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    self.stop_profile_server();
                    crate::debug::emit(&format!(
                        "profile {name}: {} is missing; using the shared server",
                        path.display()
                    ));
                }
                Err(_) => {
                    self.stop_profile_server();
                    crate::debug::emit(&format!(
                        "profile {name}: {} is unreadable; using the shared server",
                        path.display()
                    ));
                }
            }
        }
        let shared = self.home.join("app-server-control/app-server-control.sock");
        if !shared.exists() {
            let status = std::process::Command::new("codex")
                .args(["app-server", "daemon", "start"])
                .status()?;
            if !status.success() {
                return Err("could not start the shared Codex server".into());
            }
        }
        Ok(shared)
    }

    fn profile_server(&mut self, name: &str, overrides: &[String]) -> Result<PathBuf> {
        if let Some(server) = &mut self.profile_server {
            // A profile edited while the client was asleep must not keep the
            // old provider: reuse only an identical configuration.
            if server.name == name
                && server.overrides == overrides
                && server.child.try_wait()?.is_none()
            {
                return Ok(server.socket.clone());
            }
            self.stop_profile_server();
        }
        let directory = tempfile::Builder::new()
            .prefix("pisolino-codex-")
            .tempdir()?;
        // Codex refuses a socket whose parent other users could write to.
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))?;
        let socket = directory.path().join("rpc.sock");
        let mut command = std::process::Command::new("codex");
        use std::os::unix::process::CommandExt;
        // The server may own MCP children; keep them in a group this driver owns.
        command
            .args([
                "app-server",
                "--listen",
                &format!("unix://{}", socket.display()),
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .process_group(0);
        for value in overrides {
            command.args(["-c", value]);
        }
        crate::debug::emit(&format!(
            "profile server {name}: {} overrides at {}",
            overrides.len(),
            socket.display()
        ));
        let child = command.spawn()?;
        self.profile_server = Some(ProfileServer {
            name: name.to_owned(),
            overrides: overrides.to_vec(),
            socket: socket.clone(),
            child,
            _directory: directory,
        });
        // A server that never accepts would stall the launch, and a plain
        // bind() is not readiness: poll with a real connection. The budget is
        // short because installed signal handlers queue a Ctrl-C meanwhile.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if std::os::unix::net::UnixStream::connect(&socket).is_ok() {
                return Ok(socket);
            }
            let exited = match self.profile_server.as_mut() {
                Some(server) => server.child.try_wait()?,
                None => break,
            };
            if exited.is_some() || std::time::Instant::now() >= deadline {
                self.stop_profile_server();
                return Err(format!("Codex profile server {name} did not start").into());
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        Err(format!("Codex profile server {name} did not start").into())
    }

    fn stop_profile_server(&mut self) {
        let Some(mut server) = self.profile_server.take() else {
            return;
        };
        // The server leads its own group, so signal the group rather than one pid.
        let group = -(server.child.id() as i32);
        unsafe { libc::kill(group, libc::SIGTERM) };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline
            && server.child.try_wait().is_ok_and(|s| s.is_none())
        {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        // Anything the server left behind in its group goes down with it.
        unsafe { libc::kill(group, libc::SIGKILL) };
        let _ = server.child.wait();
    }

    pub fn new(args: &[OsString]) -> Result<Self> {
        let home = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".codex")))
            .ok_or("cannot resolve Codex home")?;
        Ok(Self {
            launch: Launch::parse(args)?,
            upstream: home.join("app-server-control/app-server-control.sock"),
            home,
            profile_server: None,
            permissions: None,
            workspace_count: 0,
        })
    }
}

impl AgentDriver for Driver {
    fn program(&self) -> &'static str {
        NAME
    }
    fn label(&self) -> &'static str {
        "Codex"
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
        let endpoint = Endpoint::new()?;
        let mut connected = args.to_vec();
        let remote = [
            "--remote".into(),
            format!("unix://{}", endpoint.path.display()).into(),
        ];
        if let Some(index) = connected.iter().position(|arg| arg == "--") {
            connected.splice(index..index, remote);
        } else {
            connected.extend(remote);
        }
        let runtime = CodexRuntime::new(
            endpoint,
            self.upstream.clone(),
            self.launch.persistent.clone(),
            self.permissions.clone(),
            self.workspace_count,
        );
        Ok(ManagedLaunch {
            args: connected,
            env: Vec::new(),
            runtime: Box::new(runtime),
        })
    }
    fn prepare(&mut self, args: &[OsString]) -> Result<()> {
        let launch = Launch::parse(args)?;
        self.upstream = self.upstream_for(&launch)?;
        let configuration = check_configuration(&self.upstream, &launch.cwd)?;
        self.permissions = configuration.default_permissions;
        self.workspace_count = configuration.workspace_root_count;
        if self.launch.explicit_permissions() {
            self.permissions = None;
        }
        Ok(())
    }
    fn passthrough_args(&self) -> Option<&[OsString]> {
        self.launch
            .passthrough
            .then_some(self.launch.raw.as_slice())
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.stop_profile_server();
    }
}

impl Launch {
    // A launch-level permission choice must beat the server's cwd default.
    fn explicit_permissions(&self) -> bool {
        let mut index = 0;
        while index < self.raw.len() {
            let Some(value) = self.raw[index].to_str() else {
                index += 1;
                continue;
            };
            if value == "--" {
                break;
            }
            if matches!(
                value,
                "-s" | "--sandbox"
                    | "-a"
                    | "--ask-for-approval"
                    | "--approve-for-me"
                    | "--dangerously-bypass-approvals-and-sandbox"
                    | "-p"
                    | "--profile"
            ) || (value.starts_with("-s") && value.len() > 2)
                || (value.starts_with("-a") && value.len() > 2)
                || (value.starts_with("-p") && value.len() > 2)
                || value.starts_with("--ask-for-approval=")
                || value.starts_with("--sandbox=")
                || value.starts_with("--profile=")
            {
                return true;
            }
            if matches!(value, "-c" | "--config") {
                if self
                    .raw
                    .get(index + 1)
                    .and_then(|arg| arg.to_str())
                    .is_some_and(permission_config_override)
                {
                    return true;
                }
                index += 2;
                continue;
            }
            if value
                .strip_prefix("-c")
                .is_some_and(permission_config_override)
            {
                return true;
            }
            if (value.starts_with("-c=") || value.starts_with("--config="))
                && value
                    .split_once('=')
                    .is_some_and(|(_, setting)| permission_config_override(setting))
            {
                return true;
            }
            index += 1;
        }
        false
    }

    pub fn parse(args: &[OsString]) -> Result<Self> {
        if non_interactive_command(args) || help_request(args) {
            return Ok(Self {
                initial: Vec::new(),
                persistent: Vec::new(),
                profile: None,
                cwd: std::env::current_dir()?,
                raw: args.to_vec(),
                passthrough: true,
            });
        }
        let mut persistent = Vec::new();
        let mut profile = None;
        let mut cwd = std::env::current_dir()?;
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
            if value == "resume" {
                index += 1;
                if args
                    .get(index)
                    .is_some_and(|target| !target.to_string_lossy().starts_with('-'))
                {
                    index += 1;
                }
                continue;
            }
            if matches!(value, "-C" | "--cd") {
                if let Some(path) = args.get(index + 1) {
                    if let Ok(path) = std::fs::canonicalize(path) {
                        cwd = path;
                    }
                    index += 2;
                } else {
                    index += 1;
                }
                continue;
            }
            if let Some(path) = attached_cwd(value) {
                if let Ok(path) = std::fs::canonicalize(path) {
                    cwd = path;
                }
                index += 1;
                continue;
            }
            if image_option(value) {
                index = skip_image_values(args, index);
                continue;
            }
            if value == "--remote" || value.starts_with("--remote=") {
                let consumes_value = value == "--remote"
                    && args
                        .get(index + 1)
                        .is_some_and(|next| !next.to_string_lossy().starts_with('-'));
                index += if consumes_value { 2 } else { 1 };
                continue;
            }
            if compact_option_value(value) {
                if let Some(name) = attached_profile(value) {
                    profile = name.map(str::to_owned);
                }
                persistent.push(arg.clone());
                index += 1;
                continue;
            }
            if PERSISTENT_VALUE_OPTIONS.contains(&value) {
                persistent.push(arg.clone());
                if let Some(next) = args.get(index + 1).filter(|next| *next != "--") {
                    if matches!(value, "-p" | "--profile") {
                        // The raw value still reaches the client; a name this
                        // process cannot read keeps the shared server.
                        profile = next
                            .to_str()
                            .filter(|name| profile_file_name(name))
                            .map(str::to_owned);
                    }
                    persistent.push(next.clone());
                    index += 2;
                } else {
                    if matches!(value, "-p" | "--profile") {
                        profile = None;
                    }
                    index += 1;
                }
                continue;
            }
            if PERSISTENT_BOOLEAN_OPTIONS.contains(&value) {
                persistent.push(arg.clone());
                index += 1;
                continue;
            }
            if value.starts_with('-') && value.contains('=') {
                if let Some(name) = attached_profile(value) {
                    profile = name.map(str::to_owned);
                }
                persistent.push(arg.clone());
            }
            index += 1;
        }
        let mut initial = Vec::with_capacity(args.len() + 2);
        let mut has_cwd = false;
        let mut options = true;
        let mut source = args.iter();
        while let Some(arg) = source.next() {
            if options && arg == "--" {
                options = false;
                initial.push(arg.clone());
            } else if options && (arg == "-C" || arg == "--cd") {
                has_cwd = true;
                initial.push(arg.clone());
                if let Some(value) = source.next() {
                    initial.push(value.clone());
                }
            } else if options && arg == "--remote" {
                if let Some(value) = source.next() {
                    if value.to_string_lossy().starts_with('-') {
                        initial.push(value.clone());
                    }
                }
            } else if options && arg.to_str().and_then(attached_cwd).is_some() {
                has_cwd = true;
                initial.push(arg.clone());
            } else if options && arg.to_string_lossy().starts_with("--remote=") {
                continue;
            } else {
                initial.push(arg.clone());
            }
        }
        if !has_cwd {
            let cwd_args = ["-C".into(), cwd.clone().into_os_string()];
            if let Some(index) = initial.iter().position(|arg| arg == "--") {
                initial.splice(index..index, cwd_args);
            } else {
                initial.extend(cwd_args);
            }
        }
        Ok(Self {
            initial,
            persistent,
            profile,
            cwd,
            raw: args.to_vec(),
            passthrough: false,
        })
    }
}

/// `-c` overrides for a profile's top-level scalars.
///
/// `None` when the file needs Codex's own layering — a table header, an array,
/// an inline table, a multi-line string, or a line this reader cannot forward
/// exactly. Those launches keep the shared daemon instead of starting a server
/// that is missing part of the profile.
fn profile_overrides(text: &str) -> Option<Vec<String>> {
    let mut overrides = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            return None;
        }
        let (key, value) = line.split_once('=')?;
        let key = key.trim();
        if key.is_empty()
            || key.starts_with('-')
            || !key.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
            })
        {
            return None;
        }
        let value = strip_comment(value).trim();
        if value.is_empty() || !flat_value(value) {
            return None;
        }
        overrides.push(format!("{key}={value}"));
    }
    Some(overrides)
}

/// One closed scalar on a single line: arrays, inline tables, and multi-line
/// strings need Codex's own parser.
fn flat_value(value: &str) -> bool {
    let mut characters = value.chars();
    match characters.next() {
        Some('[' | ']' | '{' | '}') => false,
        Some(quote @ ('"' | '\'')) => {
            let inner = &value[1..];
            let mut escaped = false;
            for (index, character) in inner.char_indices() {
                if escaped {
                    escaped = false;
                } else if quote == '"' && character == '\\' {
                    escaped = true;
                } else if character == quote {
                    return index + 1 == inner.len();
                }
            }
            false
        }
        _ => !value.contains(['[', ']', '{', '}']),
    }
}

fn strip_comment(value: &str) -> &str {
    let mut quote = None;
    let mut escaped = false;
    for (index, character) in value.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match (quote, character) {
            (Some('"'), '\\') => escaped = true,
            (None, '"' | '\'') => quote = Some(character),
            (Some(open), found) if open == found => quote = None,
            (None, '#') => return &value[..index],
            _ => {}
        }
    }
    value
}

struct Configuration {
    default_permissions: Option<String>,
    workspace_root_count: usize,
}

fn check_configuration(upstream: &std::path::Path, cwd: &std::path::Path) -> Result<Configuration> {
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
    let _ = socket.close(None);
    Ok(Configuration {
        default_permissions: response.result.config_default_permissions,
        workspace_root_count: response.result.config_workspace_root_count,
    })
}

enum PendingThread {
    User { resumed: bool },
    Auxiliary,
}

pub struct Codex {
    permissions: Option<String>,
    effective_permissions: Option<String>,
    network_access: Option<bool>,
    configured_workspace_count: usize,
    workspace_count: usize,
    target: Option<ResumeTarget>,
    target_connection: Option<u64>,
    target_lost: bool,
    persisted: bool,
    pending: HashMap<(u64, String), PendingThread>,
    states: HashMap<String, AgentState>,
    state_owners: HashMap<String, u64>,
    requests: HashSet<(u64, String)>,
    commands: HashSet<(u64, String)>,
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
            configured_workspace_count: 0,
            workspace_count: 0,
            target: None,
            target_connection: None,
            target_lost: false,
            persisted: false,
            pending: HashMap::new(),
            states: HashMap::new(),
            state_owners: HashMap::new(),
            requests: HashSet::new(),
            commands: HashSet::new(),
            persistent,
            fault: false,
            selections: 0,
        }
    }
    pub(crate) fn with_config(
        persistent: Vec<OsString>,
        permissions: Option<String>,
        workspace_count: usize,
    ) -> Self {
        let mut adapter = Self::new(persistent);
        adapter.permissions = permissions;
        adapter.configured_workspace_count = workspace_count;
        adapter.workspace_count = workspace_count;
        adapter
    }

    pub(crate) fn reset_connection(&self) -> Self {
        Self::with_config(
            self.persistent.clone(),
            self.permissions.clone(),
            self.configured_workspace_count,
        )
    }
    pub fn invalidate(&mut self) {
        self.fault = true;
    }
    /// Drops per-connection protocol bookkeeping when its proxy closes. The
    /// confirmed resume target becomes untrusted if its own connection dies,
    /// until another connection confirms a target.
    pub fn forget_connection(&mut self, connection: u64) {
        let before = self.pending.len();
        self.pending
            .retain(|(candidate, _), _| *candidate != connection);
        self.selections = self.selections.saturating_sub(before - self.pending.len());
        self.requests
            .retain(|(candidate, _)| *candidate != connection);
        self.commands
            .retain(|(candidate, _)| *candidate != connection);
        if self.target_connection == Some(connection) {
            if let Some(session_id) = self.target.as_ref().map(|target| target.session_id.clone()) {
                self.remove_state(&session_id);
            }
            self.target_lost = true;
        }
        // The live target connection keeps the target's state even when an
        // observer wrote it last, so the entry stays prunable later. Once the
        // target is lost, prune it by owner like any other state.
        if !self.target_lost {
            if let (Some(target), Some(owner)) = (self.target.as_ref(), self.target_connection) {
                let id = target.session_id.clone();
                if owner != connection && self.state_owners.get(&id) == Some(&connection) {
                    self.state_owners.insert(id, owner);
                }
            }
        }
        self.states
            .retain(|id, _| self.state_owners.get(id) != Some(&connection));
        self.state_owners.retain(|_, owner| *owner != connection);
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
    fn set_state(&mut self, connection: u64, id: &str, state: AgentState) -> bool {
        if self.states.len() >= 512 && !self.states.contains_key(id) {
            self.fault = true;
            return false;
        }
        self.states.insert(id.into(), state);
        self.state_owners.insert(id.into(), connection);
        true
    }
    fn remove_state(&mut self, id: &str) {
        self.states.remove(id);
        self.state_owners.remove(id);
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
    fn observe_client_message(&mut self, connection: u64, message: &protocol::Message) {
        let method = message.method.as_deref().unwrap_or("");
        if let Some(id) = message.id.clone() {
            if !message.method_present {
                self.requests.remove(&(connection, id.clone()));
            }
            if matches!(method, "thread/start" | "thread/resume" | "thread/fork") {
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
                if self.pending.insert((connection, id), pending).is_none() {
                    self.selections += 1;
                }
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
                    self.set_state(connection, id, AgentState::Busy);
                }
            }
        }
    }

    fn observe_server_message(&mut self, connection: u64, message: &protocol::Message) {
        if let Some(id) = message.id.as_ref().filter(|_| !message.method_present) {
            if let Some(pending) = self.pending.remove(&(connection, id.clone())) {
                self.selections = self.selections.saturating_sub(1);
                let thread = &message.result.thread;
                if matches!(pending, PendingThread::Auxiliary) {
                    if let Some(id) = thread.id.as_deref() {
                        self.set_state(
                            connection,
                            id,
                            Self::status_type(thread.status_type.as_deref()),
                        );
                    }
                    return;
                }
                self.effective_permissions = message.result.active_permission_profile.clone();
                self.network_access = message.result.network_access;
                self.workspace_count = self.workspace_count.max(thread.workspace_count);
                if thread.ephemeral == Some(true) || thread.parent_id.is_some() {
                    self.fault = true;
                    return;
                }
                if let (Some(id), Some(cwd)) = (
                    thread.id.as_deref(),
                    message.result.cwd.as_deref().or(thread.cwd.as_deref()),
                ) {
                    self.set_state(
                        connection,
                        id,
                        Self::status_type(thread.status_type.as_deref()),
                    );
                    self.target = Some(ResumeTarget {
                        session_id: id.into(),
                        cwd: cwd.into(),
                    });
                    self.target_connection = Some(connection);
                    self.target_lost = false;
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
                if !self.set_state(
                    connection,
                    id,
                    Self::status_type(message.params.thread.status_type.as_deref()),
                ) {
                    return;
                }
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
                    self.remove_state(id);
                } else {
                    self.set_state(
                        connection,
                        id,
                        Self::status_type(message.params.status_type.as_deref()),
                    );
                }
            }
            "turn/started" => {
                self.set_state(connection, id, AgentState::Busy);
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
                    self.remove_state(id);
                }
            }
            "item/started"
                if message.params.item.item_type.as_deref() == Some("commandExecution") =>
            {
                if let Some(item) = message.params.item.id.as_deref() {
                    self.commands.insert((connection, item.into()));
                }
            }
            "item/completed" => {
                let item = &message.params.item;
                if item.item_type.as_deref() != Some("commandExecution")
                    || item.exit_code_number
                    || matches!(item.status.as_deref(), Some("failed" | "declined"))
                {
                    if let Some(item) = item.id.as_deref() {
                        self.commands.remove(&(connection, item.into()));
                    }
                }
            }
            "serverRequest/resolved" => {
                if let Some(request_id) = message.params.request_id.as_ref() {
                    self.requests.remove(&(connection, request_id.clone()));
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
                if !self.set_state(connection, receiver, state) {
                    break;
                }
            }
        }
        if message.id.is_some() && message.method_present {
            self.requests
                .insert((connection, message.id.clone().unwrap()));
        }
        if self.requests.len() > 512 || self.commands.len() > 512 {
            self.fault = true;
        }
    }
}

impl Codex {
    pub fn prepare_client(&mut self, message: &mut Value) -> bool {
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
    pub fn prepare_client_text(&mut self, text: &mut tungstenite::Utf8Bytes) -> bool {
        self.prepare_client_text_from(0, text)
    }
    pub fn prepare_client_text_from(
        &mut self,
        connection: u64,
        text: &mut tungstenite::Utf8Bytes,
    ) -> bool {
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
        self.observe_client_message(connection, &message);
        changed
    }
    pub fn observe_server_text(&mut self, text: &str) {
        self.observe_server_text_from(0, text);
    }
    pub fn observe_server_text_from(&mut self, connection: u64, text: &str) {
        match protocol::parse(text) {
            Ok(message) => self.observe_server_message(connection, &message),
            Err(_) => self.invalidate(),
        }
    }
    pub fn state(&self) -> AgentState {
        if self.fault || self.target_lost || self.selections > 0 {
            return AgentState::Unknown;
        }
        let Some(target) = &self.target else {
            return AgentState::Unknown;
        };
        if self.workspace_count > 1 {
            return AgentState::Unknown;
        }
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
    pub fn resume_target(&self) -> Option<&ResumeTarget> {
        self.target.as_ref()
    }
    pub fn observe_client(&mut self, message: &Value) {
        self.observe_client_from(0, message);
    }
    pub fn observe_client_from(&mut self, connection: u64, message: &Value) {
        self.observe_client_message(connection, &protocol::from_value(message));
    }
    pub fn observe_server(&mut self, message: &Value) {
        self.observe_server_from(0, message);
    }
    pub fn observe_server_from(&mut self, connection: u64, message: &Value) {
        self.observe_server_message(connection, &protocol::from_value(message));
    }
    pub fn resume_args(&self) -> Result<Vec<OsString>> {
        let target = self
            .target
            .as_ref()
            .filter(|_| self.persisted)
            .ok_or("no saved Codex conversation is available for resume")?;
        let mut args = vec!["resume".into(), target.session_id.clone().into()];
        args.extend(self.persistent.clone());
        args.extend(["-C".into(), target.cwd.clone().into_os_string()]);
        Ok(args)
    }
    pub fn shutdown_input(&self) -> &'static [u8] {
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
    fn profile_flag_is_captured_in_every_accepted_shape() {
        for args in [
            vec!["-p", "deepseek"],
            vec!["--profile", "deepseek"],
            vec!["-p=deepseek"],
            vec!["--profile=deepseek"],
            vec!["-pdeepseek"],
        ] {
            let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
            let launch = Launch::parse(&args).unwrap();
            assert_eq!(launch.profile.as_deref(), Some("deepseek"), "{args:?}");
            assert!(
                launch.persistent.contains(&"-p".into())
                    || launch.persistent.iter().any(|arg| {
                        let value = arg.to_string_lossy();
                        value.starts_with("-p") || value.starts_with("--profile")
                    })
            );
        }
        assert_eq!(Launch::parse(&[]).unwrap().profile, None);
        // A later unusable flag must not leave an earlier name in effect.
        for args in [
            vec!["-p", "good", "-p=../x"],
            vec!["-p", "good", "--profile="],
            vec!["-p", "good", "-p"],
            vec!["-p", "good", "--profile", ""],
        ] {
            let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
            assert_eq!(Launch::parse(&args).unwrap().profile, None, "{args:?}");
        }
    }

    #[test]
    fn profile_overrides_refuse_anything_codex_must_layer() {
        let flat = concat!(
            "# Codex profile for DeepSeek\n",
            "model_provider = \"deepseek\"\n",
            "model = \"deepseek-flash\"\n",
            "model_context_window = 1048576\n",
            "model_catalog_json = \"~/.codex/models.json\"\n",
            "web_search = \"disabled\" # trailing comment\n",
            "show_raw_agent_reasoning = true\n",
            "model_reasoning_summary = \"a \\\" # b\"\n",
        );
        assert_eq!(
            profile_overrides(flat),
            Some(
                vec![
                    "model_provider=\"deepseek\"",
                    "model=\"deepseek-flash\"",
                    "model_context_window=1048576",
                    "model_catalog_json=\"~/.codex/models.json\"",
                    "web_search=\"disabled\"",
                    "show_raw_agent_reasoning=true",
                    "model_reasoning_summary=\"a \\\" # b\"",
                ]
                .into_iter()
                .map(str::to_owned)
                .collect()
            )
        );
        for unsupported in [
            "model_provider = \"deepseek\"\n[permissions.workspace_write]\nextends = \":workspace\"\n",
            "model_provider = \"deepseek\"\nsandbox_permissions = [\"disk\"]\n",
            "model_provider = \"deepseek\"\nsandbox = { mode = \"read-only\" }\n",
            "model_provider = \"deepseek\"\npersonality = \"\"\"multi\nline\"\"\"\n",
            "not a key value line\n",
        ] {
            assert_eq!(profile_overrides(unsupported), None, "{unsupported}");
        }
    }

    #[test]
    fn explicit_permission_arguments_disable_default_profile_injection() {
        for args in [
            vec!["--sandbox=read-only"],
            vec!["-sread-only"],
            vec!["--ask-for-approval=never"],
            vec!["-c", "sandbox_mode=\"read-only\""],
            vec!["-c", "sandbox_workspace_write.network_access=false"],
            vec!["-c", "approval_policy=\"never\""],
            vec!["--profile", "custom"],
            vec!["--profile=custom"],
            vec!["-p", "custom"],
            vec!["-p=custom"],
            vec!["-pcustom"],
        ] {
            let launch =
                Launch::parse(&args.into_iter().map(Into::into).collect::<Vec<_>>()).unwrap();
            assert!(launch.explicit_permissions());
        }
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
        assert!(adapter.pending.contains_key(&(0, "7".into())));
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
    fn reconnect_reset_restores_launch_workspace_observation() {
        let mut adapter = Codex::with_config(Vec::new(), None, 1);
        adapter.workspace_count = 2;
        let reset = adapter.reset_connection();
        assert_eq!(reset.workspace_count, 1);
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
