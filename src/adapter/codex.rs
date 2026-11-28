mod protocol;

use super::{
    codex_runtime::CodexRuntime, Agent, AgentDriver, AgentSpec, AgentState, ManagedLaunch,
    ResumeTarget,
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
    build: agent,
    reporter: None,
};

pub fn agent(args: &[OsString], _stdin_is_tty: bool) -> Result<Agent> {
    let driver = Driver::new(args)?;
    Ok(if driver.launch.unsupervised {
        Agent::Unsupervised {
            program: NAME,
            args: args.to_vec(),
            exec: false,
        }
    } else {
        Agent::Supervised(Box::new(driver))
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Replay,
    Permission,
    Profile,
    Config,
    Cwd,
    Remote,
    Image,
    Picker,
    LaunchOnly,
    Unsupported,
    Direct,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Arity {
    None,
    Value,
    Values,
}

struct OptionSpec {
    names: &'static [&'static str],
    arity: Arity,
    role: Role,
    compact: bool,
}

const OPTIONS: &[OptionSpec] = &[
    OptionSpec {
        names: &["-m", "--model"],
        arity: Arity::Value,
        role: Role::Replay,
        compact: true,
    },
    OptionSpec {
        names: &["--enable"],
        arity: Arity::Value,
        role: Role::Replay,
        compact: false,
    },
    OptionSpec {
        names: &["--disable"],
        arity: Arity::Value,
        role: Role::Replay,
        compact: false,
    },
    OptionSpec {
        names: &["--remote-auth-token-env"],
        arity: Arity::Value,
        role: Role::Unsupported,
        compact: false,
    },
    OptionSpec {
        names: &["--local-provider"],
        arity: Arity::Value,
        role: Role::Replay,
        compact: false,
    },
    OptionSpec {
        names: &["--add-dir"],
        arity: Arity::Value,
        role: Role::Unsupported,
        compact: false,
    },
    OptionSpec {
        names: &["-s", "--sandbox"],
        arity: Arity::Value,
        role: Role::Permission,
        compact: true,
    },
    OptionSpec {
        names: &["-a", "--ask-for-approval"],
        arity: Arity::Value,
        role: Role::Permission,
        compact: true,
    },
    OptionSpec {
        names: &["-p", "--profile"],
        arity: Arity::Value,
        role: Role::Profile,
        compact: true,
    },
    OptionSpec {
        names: &["-c", "--config"],
        arity: Arity::Value,
        role: Role::Config,
        compact: true,
    },
    OptionSpec {
        names: &["--approve-for-me"],
        arity: Arity::None,
        role: Role::Permission,
        compact: false,
    },
    OptionSpec {
        names: &["--dangerously-bypass-approvals-and-sandbox"],
        arity: Arity::None,
        role: Role::Permission,
        compact: false,
    },
    OptionSpec {
        names: &["--yolo"],
        arity: Arity::None,
        role: Role::Permission,
        compact: false,
    },
    OptionSpec {
        names: &["--not-so-yolo"],
        arity: Arity::None,
        role: Role::Permission,
        compact: false,
    },
    OptionSpec {
        names: &["--oss"],
        arity: Arity::None,
        role: Role::Replay,
        compact: false,
    },
    OptionSpec {
        names: &["--strict-config"],
        arity: Arity::None,
        role: Role::Replay,
        compact: false,
    },
    OptionSpec {
        names: &["--search"],
        arity: Arity::None,
        role: Role::Replay,
        compact: false,
    },
    OptionSpec {
        names: &["--no-alt-screen"],
        arity: Arity::None,
        role: Role::Replay,
        compact: false,
    },
    OptionSpec {
        names: &["--no-daemon"],
        arity: Arity::None,
        role: Role::Unsupported,
        compact: false,
    },
    OptionSpec {
        names: &["--dangerously-bypass-hook-trust"],
        arity: Arity::None,
        role: Role::Replay,
        compact: false,
    },
    OptionSpec {
        names: &["-C", "--cd"],
        arity: Arity::Value,
        role: Role::Cwd,
        compact: true,
    },
    OptionSpec {
        names: &["--remote"],
        arity: Arity::Value,
        role: Role::Remote,
        compact: false,
    },
    OptionSpec {
        names: &["-i", "--image"],
        arity: Arity::Values,
        role: Role::Image,
        compact: true,
    },
    OptionSpec {
        names: &["--last"],
        arity: Arity::None,
        role: Role::Picker,
        compact: false,
    },
    OptionSpec {
        names: &["--all"],
        arity: Arity::None,
        role: Role::Picker,
        compact: false,
    },
    OptionSpec {
        names: &["--include-non-interactive"],
        arity: Arity::None,
        role: Role::Picker,
        compact: false,
    },
    OptionSpec {
        names: &["--worktree"],
        arity: Arity::None,
        role: Role::LaunchOnly,
        compact: false,
    },
    OptionSpec {
        names: &["-h", "--help", "-help"],
        arity: Arity::None,
        role: Role::Direct,
        compact: false,
    },
    OptionSpec {
        names: &["-V", "--version", "-version"],
        arity: Arity::None,
        role: Role::Direct,
        compact: false,
    },
];

struct Subcommand {
    names: &'static [&'static str],
    interactive: bool,
}

const SUBCOMMANDS: &[Subcommand] = &[
    Subcommand {
        names: &["resume"],
        interactive: true,
    },
    Subcommand {
        names: &["fork"],
        interactive: true,
    },
    Subcommand {
        names: &["agents"],
        interactive: false,
    },
    Subcommand {
        names: &["exec", "e"],
        interactive: false,
    },
    Subcommand {
        names: &["review"],
        interactive: false,
    },
    Subcommand {
        names: &["login"],
        interactive: false,
    },
    Subcommand {
        names: &["logout"],
        interactive: false,
    },
    Subcommand {
        names: &["mcp"],
        interactive: false,
    },
    Subcommand {
        names: &["plugin"],
        interactive: false,
    },
    Subcommand {
        names: &["app-server"],
        interactive: false,
    },
    Subcommand {
        names: &["remote-control"],
        interactive: false,
    },
    Subcommand {
        names: &["completion"],
        interactive: false,
    },
    Subcommand {
        names: &["update"],
        interactive: false,
    },
    Subcommand {
        names: &["doctor"],
        interactive: false,
    },
    Subcommand {
        names: &["sandbox"],
        interactive: false,
    },
    Subcommand {
        names: &["debug"],
        interactive: false,
    },
    Subcommand {
        names: &["apply", "a"],
        interactive: false,
    },
    Subcommand {
        names: &["queue"],
        interactive: false,
    },
    Subcommand {
        names: &["archive"],
        interactive: false,
    },
    Subcommand {
        names: &["delete"],
        interactive: false,
    },
    Subcommand {
        names: &["migrate-rollouts"],
        interactive: false,
    },
    Subcommand {
        names: &["migrate-nfs-db"],
        interactive: false,
    },
    Subcommand {
        names: &["unarchive"],
        interactive: false,
    },
    Subcommand {
        names: &["cloud"],
        interactive: false,
    },
    Subcommand {
        names: &["exec-server"],
        interactive: false,
    },
    Subcommand {
        names: &["features"],
        interactive: false,
    },
    Subcommand {
        names: &["help"],
        interactive: false,
    },
];

fn option_spec(name: &str) -> Option<&'static OptionSpec> {
    OPTIONS.iter().find(|spec| spec.names.contains(&name))
}

fn match_option(token: &str) -> Option<(&'static OptionSpec, Option<&str>)> {
    if let Some(spec) = option_spec(token) {
        return Some((spec, None));
    }
    if let Some((name, value)) = token.split_once('=') {
        if let Some(spec) = option_spec(name).filter(|spec| spec.arity != Arity::None) {
            return Some((spec, Some(value)));
        }
    }
    if token.len() > 2 && token.starts_with('-') && !token.starts_with("--") {
        for spec in OPTIONS.iter().filter(|spec| spec.compact) {
            for name in spec.names {
                if name.len() == 2 && token.starts_with(name) {
                    let value = &token[name.len()..];
                    return Some((spec, Some(value.strip_prefix('=').unwrap_or(value))));
                }
            }
        }
    }
    None
}

fn profile_option(spec: &OptionSpec) -> bool {
    spec.names.contains(&"-p")
}

fn subcommand(value: &str) -> Option<&'static Subcommand> {
    SUBCOMMANDS
        .iter()
        .find(|entry| entry.names.contains(&value))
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
    pub replayed_options: Vec<OsString>,
    /// `-p/--profile`: Codex's own config layer, served by the app server.
    pub profile: Option<String>,
    pub cwd: PathBuf,
    pub unsupervised: bool,
    explicit_permissions: bool,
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
/// client only, and a remote session is served with the shared server's
/// provider, so a profile launch gets its own server carrying the profile's
/// values.
struct ProfileServer {
    name: String,
    overrides: Vec<String>,
    socket: PathBuf,
    child: std::process::Child,
    _directory: tempfile::TempDir,
}

impl Driver {
    /// A profile launch is served by its own app server; everything else keeps
    /// using the shared server.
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
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))?;
        let socket = directory.path().join("rpc.sock");
        let mut command = std::process::Command::new("codex");
        use std::os::unix::process::CommandExt;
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
        let group = -(server.child.id() as i32);
        unsafe { libc::kill(group, libc::SIGTERM) };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline
            && server.child.try_wait().is_ok_and(|s| s.is_none())
        {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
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
    fn resume_hint(&self, args: &[OsString]) -> String {
        format!(
            "Resume this session with\n{}",
            crate::supervisor::resume_command(NAME, args)
        )
    }
    fn launch(&mut self, args: &[OsString]) -> Result<ManagedLaunch> {
        let launch = Launch::parse(args)?;
        self.upstream = self.upstream_for(&launch)?;
        let configuration = check_configuration(&self.upstream, &launch.cwd)?;
        self.permissions = configuration.default_permissions;
        self.workspace_count = configuration.workspace_root_count;
        if self.launch.explicit_permissions {
            self.permissions = None;
        }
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
            self.launch.replayed_options.clone(),
            self.permissions.clone(),
            self.workspace_count,
        );
        Ok(ManagedLaunch {
            args: connected,
            env: Vec::new(),
            runtime: Box::new(runtime),
        })
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.stop_profile_server();
    }
}

impl Launch {
    pub fn parse(args: &[OsString]) -> Result<Self> {
        let mut initial = Vec::with_capacity(args.len() + 2);
        let mut replayed_options = Vec::new();
        let mut profile = None;
        let mut cwd = std::env::current_dir()?;
        let mut has_cwd = false;
        let mut explicit_permissions = false;
        let mut permission_choice = false;
        let mut resuming = false;
        let mut seen_positional = false;
        let mut index = 0;
        while index < args.len() {
            let arg = &args[index];
            let Some(value) = arg.to_str() else {
                if arg.as_encoded_bytes().first() == Some(&b'-') {
                    return Self::unsupervised();
                }
                seen_positional = true;
                initial.push(arg.clone());
                index += 1;
                continue;
            };
            if value == "--" {
                initial.extend_from_slice(&args[index..]);
                break;
            }
            let Some((spec, attached)) = match_option(value) else {
                if value.starts_with('-') && value != "-" {
                    return Self::unsupervised();
                }
                if !seen_positional {
                    seen_positional = true;
                    if let Some(entry) = subcommand(value) {
                        if !entry.interactive {
                            return Self::unsupervised();
                        }
                        resuming = true;
                    }
                }
                initial.push(arg.clone());
                index += 1;
                continue;
            };
            if matches!(spec.role, Role::Direct | Role::Unsupported) {
                return Self::unsupervised();
            }
            let mut consumed = 1;
            let mut option_value = attached;
            match spec.arity {
                Arity::Values => {
                    while args
                        .get(index + consumed)
                        .and_then(|arg| arg.to_str())
                        .is_some_and(|value| !value.starts_with('-'))
                    {
                        consumed += 1;
                    }
                }
                Arity::Value
                    if attached.is_none()
                        && args.get(index + 1).is_some_and(|next| next != "--") =>
                {
                    consumed = 2;
                    option_value = args[index + 1].to_str();
                }
                _ => {}
            }
            if spec.role == Role::Remote
                && consumed == 2
                && args[index + 1].as_encoded_bytes().first() == Some(&b'-')
            {
                consumed = 1;
                option_value = None;
            }
            let permission_here = match spec.role {
                Role::Permission => true,
                Role::Config => option_value.is_some_and(permission_config_override),
                _ => false,
            };
            if permission_here || spec.role == Role::Profile {
                explicit_permissions = true;
                permission_choice |= permission_here;
            }
            if spec.role == Role::Cwd {
                has_cwd = true;
                let path = match (attached, consumed) {
                    (Some(path), _) => Some(std::path::Path::new(path)),
                    (None, 2) => Some(std::path::Path::new(&args[index + 1])),
                    _ => None,
                };
                if let Some(path) = path.and_then(|path| std::fs::canonicalize(path).ok()) {
                    cwd = path;
                }
            }
            if profile_option(spec) {
                profile = option_value
                    .filter(|name| profile_file_name(name))
                    .map(str::to_owned);
            }
            let replayed = match spec.role {
                Role::Replay | Role::Profile => true,
                Role::Config => !permission_here,
                _ => false,
            };
            if replayed {
                replayed_options.extend_from_slice(&args[index..index + consumed]);
            }
            if spec.role != Role::Remote {
                initial.extend_from_slice(&args[index..index + consumed]);
            }
            index += consumed;
        }
        if resuming && permission_choice {
            return Self::unsupervised();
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
            replayed_options,
            profile,
            cwd,
            unsupervised: false,
            explicit_permissions,
        })
    }

    fn unsupervised() -> Result<Self> {
        Ok(Self {
            initial: Vec::new(),
            replayed_options: Vec::new(),
            profile: None,
            cwd: std::env::current_dir()?,
            unsupervised: true,
            explicit_permissions: false,
        })
    }
}

/// `-c` overrides for a profile's top-level scalars.
///
/// `None` when the file needs Codex's own layering — a table header, an array,
/// an inline table, a multi-line string, or a line this reader cannot forward
/// exactly. Those launches keep the shared server instead of starting a server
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
        crate::eintr::EintrRetry(crate::eintr::retry_eintr(|| UnixStream::connect(upstream))?);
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

enum PendingSession {
    User { resumed: bool },
    SideSession,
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
    pending: HashMap<(u64, String), PendingSession>,
    states: HashMap<String, AgentState>,
    state_owners: HashMap<String, u64>,
    requests: HashSet<(u64, String)>,
    commands: HashSet<(u64, String)>,
    replayed_options: Vec<OsString>,
    fault: bool,
    session_selections: usize,
}

impl Codex {
    pub fn new(replayed_options: Vec<OsString>) -> Self {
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
            replayed_options,
            fault: false,
            session_selections: 0,
        }
    }
    pub(crate) fn with_config(
        replayed_options: Vec<OsString>,
        permissions: Option<String>,
        workspace_count: usize,
    ) -> Self {
        let mut adapter = Self::new(replayed_options);
        adapter.permissions = permissions;
        adapter.configured_workspace_count = workspace_count;
        adapter.workspace_count = workspace_count;
        adapter
    }

    pub(crate) fn reset_connection(&self) -> Self {
        Self::with_config(
            self.replayed_options.clone(),
            self.permissions.clone(),
            self.configured_workspace_count,
        )
    }
    pub fn invalidate(&mut self) {
        self.fault = true;
    }
    /// Drops per-connection protocol bookkeeping when its proxy closes. The
    /// confirmed resume target becomes untrusted if its own connection dies,
    /// until another connection confirms a target. State an observer wrote for
    /// the live target moves to that connection, so it is still pruned later.
    pub fn forget_connection(&mut self, connection: u64) {
        let before = self.pending.len();
        self.pending
            .retain(|(candidate, _), _| *candidate != connection);
        self.session_selections = self
            .session_selections
            .saturating_sub(before - self.pending.len());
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
            self.session_selections,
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

fn side_session_request(value: &Value) -> bool {
    value["params"]["ephemeral"].as_bool() == Some(true)
        && value["params"]["threadSource"]
            .as_str()
            .is_some_and(|source| source != "user")
}

fn side_session_message(message: &protocol::Message) -> bool {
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
                let pending = if side_session_message(message) {
                    PendingSession::SideSession
                } else {
                    PendingSession::User {
                        resumed: method == "thread/resume",
                    }
                };
                if self.pending.insert((connection, id), pending).is_none() {
                    self.session_selections += 1;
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
                self.session_selections = self.session_selections.saturating_sub(1);
                let thread = &message.result.thread;
                if matches!(pending, PendingSession::SideSession) {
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
                    self.persisted = matches!(pending, PendingSession::User { resumed: true })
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
        if side_session_request(message) {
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
        if !side_session_message(&message) {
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
        if self.fault || self.target_lost || self.session_selections > 0 {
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
            .ok_or("no saved Codex session is available for resume")?;
        let mut args = vec!["resume".into(), target.session_id.clone().into()];
        args.extend(self.replayed_options.clone());
        args.extend(["-C".into(), target.cwd.clone().into_os_string()]);
        Ok(args)
    }
    pub fn shutdown_input(&self) -> &'static [u8] {
        b"\x03"
    }
}

#[cfg(test)]
#[path = "codex_tests.rs"]
mod tests;
