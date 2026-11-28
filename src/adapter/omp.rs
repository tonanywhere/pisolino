use self::{
    launch::{launch_auth, Launch},
    runtime::OmpRuntime,
};
use super::{Agent, AgentDriver, AgentSpec, ManagedLaunch};
use crate::Result;
use std::{ffi::OsString, os::unix::net::UnixListener};

mod launch;
mod protocol;
mod runtime;
mod state;

const NAME: &str = "omp";
pub const SPEC: AgentSpec = AgentSpec {
    name: NAME,
    build: agent,
    helper: None,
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
}

impl Driver {
    pub fn new(args: &[OsString], stdin_is_tty: bool) -> Result<Self> {
        Ok(Self {
            launch: Launch::parse(args, stdin_is_tty)?,
        })
    }
}

impl AgentDriver for Driver {
    fn program(&self) -> &'static str {
        NAME
    }

    fn label(&self) -> &'static str {
        "OMP"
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
        let socket_directory = tempfile::Builder::new().prefix("pisolino-omp-").tempdir()?;
        let socket_path = socket_directory.path().join("control.sock");
        let listener = UnixListener::bind(&socket_path)?;
        listener.set_nonblocking(true)?;
        let extension_directory = tempfile::Builder::new()
            .prefix("pisolino-omp-extension-")
            .tempdir()?;
        let extension_path = extension_directory.path().join("omp_extension.ts");
        std::fs::write(&extension_path, include_str!("omp_extension.ts"))?;
        std::fs::write(
            extension_directory.path().join("omp_socket_writer.ts"),
            include_str!("omp_socket_writer.ts"),
        )?;
        std::fs::write(
            extension_directory.path().join("omp_shutdown_gate.ts"),
            include_str!("omp_shutdown_gate.ts"),
        )?;
        let auth = launch_auth()?;
        let connected = self
            .launch
            .inject_extension(args, extension_path.as_os_str());
        let env = vec![
            (
                "PISOLINO_OMP_SOCKET".into(),
                socket_path.clone().into_os_string(),
            ),
            ("PISOLINO_OMP_AUTH".into(), auth.clone().into()),
        ];
        let runtime = OmpRuntime::new(
            socket_directory,
            listener,
            extension_directory,
            auth,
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
#[path = "omp_tests.rs"]
mod tests;
