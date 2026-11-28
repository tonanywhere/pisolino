use self::{
    launch::{launch_token, Launch},
    reporter::{hook_command, reporter_main, settings_json, REPORTER_ARG, SOCKET_ENV, TOKEN_ENV},
    runtime::ClaudeRuntime,
};
use super::{Agent, AgentDriver, AgentSpec, ManagedLaunch};
use crate::Result;
use std::{ffi::OsString, os::unix::net::UnixDatagram, path::PathBuf};

mod launch;
mod reporter;
mod runtime;
mod state;

const NAME: &str = "claude";
pub const SPEC: AgentSpec = AgentSpec {
    name: NAME,
    build: agent,
    reporter: Some((REPORTER_ARG, reporter_main)),
};

pub fn agent(args: &[OsString], stdin_is_tty: bool) -> Result<Agent> {
    let driver = Driver::new(args, stdin_is_tty)?;
    Ok(if driver.launch.unsupervised {
        Agent::Unsupervised {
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
    reporter_command: String,
}

impl Driver {
    pub fn new(args: &[OsString], stdin_is_tty: bool) -> Result<Self> {
        let mut launch = Launch::parse(args, stdin_is_tty)?;
        let (reporter_command, reporter_ready) = if launch.unsupervised {
            (String::new(), true)
        } else {
            hook_command()?
        };
        if !reporter_ready {
            launch.replayable = false;
        }
        Ok(Self {
            launch,
            cwd: std::env::current_dir()?,
            reporter_command,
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

    fn resume_hint(&self, args: &[OsString]) -> String {
        format!(
            "Resume this session with\n{}",
            crate::supervisor::resume_command(NAME, args)
        )
    }

    fn launch(&mut self, args: &[OsString]) -> Result<ManagedLaunch> {
        let socket_directory = tempfile::Builder::new()
            .prefix("pisolino-claude-")
            .tempdir()?;
        let socket_path = socket_directory.path().join("hook.sock");
        let socket = UnixDatagram::bind(&socket_path)?;
        socket.set_nonblocking(true)?;
        let token = launch_token()?;
        let mut connected = args.to_vec();
        if !self.launch.has_settings {
            let settings = settings_json(&self.reporter_command)?;
            let values: [OsString; 2] = ["--settings".into(), settings.into()];
            if let Some(index) = connected.iter().position(|arg| arg == "--") {
                connected.splice(index..index, values);
            } else {
                connected.extend(values);
            }
        }
        let env = vec![
            (OsString::from(SOCKET_ENV), socket_path.into_os_string()),
            (OsString::from(TOKEN_ENV), OsString::from(&token)),
        ];
        let runtime = ClaudeRuntime::new(
            socket_directory,
            socket,
            token,
            self.cwd.clone(),
            self.launch.replayed_options.clone(),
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
