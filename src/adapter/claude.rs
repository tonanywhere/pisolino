use self::{
    launch::{launch_auth, Launch},
    relay::{hook_command, relay_main, settings_json, AUTH_ENV, RELAY_ARG, SOCKET_ENV},
    runtime::ClaudeRuntime,
};
use super::{Agent, AgentDriver, AgentSpec, ManagedLaunch};
use crate::Result;
use std::{ffi::OsString, os::unix::net::UnixDatagram, path::PathBuf};

mod launch;
mod relay;
mod runtime;
mod state;

const NAME: &str = "claude";
pub const SPEC: AgentSpec = AgentSpec {
    name: NAME,
    build: agent,
    helper: Some((RELAY_ARG, relay_main)),
};

pub fn agent(args: &[OsString], stdin_is_tty: bool) -> Result<Agent> {
    let driver = Driver::new(args, stdin_is_tty)?;
    Ok(if driver.launch.passthrough {
        Agent::Passthrough {
            program: NAME,
            args: args.to_vec(),
            exec: true,
        }
    } else {
        Agent::Supervised(Box::new(driver))
    })
}

pub struct Driver {
    launch: Launch,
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
}

#[cfg(test)]
#[path = "claude_tests.rs"]
mod tests;
