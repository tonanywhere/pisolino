use self::{
    launch::{launch_auth, Launch},
    runtime::OpencodeRuntime,
};
use super::{Agent, AgentDriver, AgentSpec, ManagedLaunch};
use crate::Result;
use std::{ffi::OsString, os::unix::net::UnixListener};

mod launch;
mod protocol;
mod runtime;
mod state;

const NAME: &str = "opencode";
pub const SPEC: AgentSpec = AgentSpec {
    name: NAME,
    build: agent,
    helper: None,
};

pub fn agent(args: &[OsString], stdin_is_tty: bool) -> Result<Agent> {
    agent_with(args, stdin_is_tty, |name| std::env::var_os(name).is_some())
}

fn agent_with(
    args: &[OsString],
    stdin_is_tty: bool,
    is_set: impl Fn(&str) -> bool,
) -> Result<Agent> {
    let plugin_blocked = is_set("OPENCODE_TUI_CONFIG") || is_set("OPENCODE_PURE");
    let driver = Driver::new(args, stdin_is_tty, plugin_blocked)?;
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
    pub fn new(args: &[OsString], stdin_is_tty: bool, plugin_blocked: bool) -> Result<Self> {
        Ok(Self {
            launch: Launch::parse(args, stdin_is_tty, plugin_blocked)?,
        })
    }
}

impl AgentDriver for Driver {
    fn program(&self) -> &'static str {
        NAME
    }

    fn label(&self) -> &'static str {
        "opencode"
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
            .prefix("pisolino-opencode-")
            .tempdir()?;
        let socket_path = socket_directory.path().join("control.sock");
        let listener = UnixListener::bind(&socket_path)?;
        listener.set_nonblocking(true)?;
        let plugin_directory = tempfile::Builder::new()
            .prefix("pisolino-opencode-plugin-")
            .tempdir()?;
        let plugin_path = plugin_directory.path().join("opencode_plugin.ts");
        std::fs::write(&plugin_path, include_str!("opencode_plugin.ts"))?;
        std::fs::write(
            plugin_directory.path().join("opencode_socket_writer.ts"),
            include_str!("opencode_socket_writer.ts"),
        )?;
        std::fs::write(
            plugin_directory.path().join("opencode_shutdown_gate.ts"),
            include_str!("opencode_shutdown_gate.ts"),
        )?;
        let tui_config_path = plugin_directory.path().join("tui.json");
        let plugin = plugin_path
            .to_str()
            .ok_or("opencode plugin path is not valid UTF-8")?;
        let tui_config = serde_json::json!({ "plugin": [plugin] });
        std::fs::write(&tui_config_path, serde_json::to_vec(&tui_config)?)?;
        let auth = launch_auth()?;
        let env = vec![
            (
                "PISOLINO_OPENCODE_SOCKET".into(),
                socket_path.clone().into_os_string(),
            ),
            ("PISOLINO_OPENCODE_AUTH".into(), auth.clone().into()),
            (
                "OPENCODE_TUI_CONFIG".into(),
                tui_config_path.into_os_string(),
            ),
        ];
        let runtime = OpencodeRuntime::new(
            socket_directory,
            listener,
            plugin_directory,
            auth,
            self.launch.persistent.clone(),
        );
        Ok(ManagedLaunch {
            args: args.to_vec(),
            env,
            runtime: Box::new(runtime),
        })
    }
}

#[cfg(test)]
#[path = "opencode_tests.rs"]
mod tests;
