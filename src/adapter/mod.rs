pub mod claude;
pub mod codex;
pub mod codex_runtime;
pub mod omp;

use std::{ffi::OsString, os::fd::RawFd, path::PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    Unknown,
    Busy,
    Idle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResumeTarget {
    pub session_id: String,
    pub cwd: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PollFd {
    pub fd: RawFd,
    pub events: i16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShutdownAction {
    Noop,
    Prepare,
    WaitForChild,
    SendPty(&'static [u8]),
}

pub struct ManagedLaunch {
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    pub runtime: Box<dyn AgentRuntime>,
}

pub trait AgentRuntime {
    fn fds(&self) -> &[PollFd];
    fn pump(&mut self, revents: &[i16]) -> crate::Result<()>;
    fn state(&self) -> AgentState;
    fn resume_target(&self) -> Option<&ResumeTarget>;
    fn resume_identity(&self) -> Option<&str>;
    fn resume_args(&self) -> crate::Result<Vec<OsString>>;
    fn diagnostics(&self) -> String;
    fn request_shutdown(&mut self) -> crate::Result<ShutdownAction>;
    fn cancel_shutdown(&mut self) -> crate::Result<()>;
    fn shutdown_tick(&mut self) -> crate::Result<Option<&'static [u8]>>;
    fn shutdown_pending(&self) -> bool;
    fn disconnected(&self) -> bool {
        false
    }
    fn disconnect_timed_out(&self) -> bool {
        false
    }
    fn shutdown_ready(&self) -> bool {
        false
    }
    fn commit_shutdown(&mut self) -> bool {
        false
    }
    fn shutdown_accepted(&self) -> bool {
        false
    }
    fn shutdown_revoked(&mut self) -> bool {
        false
    }
    fn accepts_interrupt_exit(&self, _status: &std::process::ExitStatus) -> bool {
        false
    }
    fn set_child_pid(&mut self, _pid: u32) {}
}

pub trait AgentDriver {
    fn program(&self) -> &'static str;
    fn label(&self) -> &'static str;
    fn initial_args(&mut self) -> Vec<OsString>;
    fn launch(&mut self, args: &[OsString]) -> crate::Result<ManagedLaunch>;
    fn prepare(&mut self, args: &[OsString]) -> crate::Result<()>;
    fn final_exit_hint(&self, args: &[OsString]) -> String;
    fn passthrough_args(&self) -> Option<&[OsString]> {
        None
    }
    fn passthrough_exec(&self) -> bool {
        false
    }
}

pub struct AgentSpec {
    pub name: &'static str,
    #[allow(clippy::type_complexity)]
    pub build: fn(&[OsString], bool) -> crate::Result<Box<dyn AgentDriver>>,
}

const AGENTS: &[AgentSpec] = &[codex::SPEC, claude::SPEC, omp::SPEC];

pub fn driver(name: &str, args: &[OsString]) -> crate::Result<Box<dyn AgentDriver>> {
    let stdin_is_tty = unsafe { libc::isatty(0) == 1 };
    let spec = AGENTS
        .iter()
        .find(|spec| spec.name == name)
        .ok_or_else(|| format!("unsupported agent: {name}"))?;
    (spec.build)(args, stdin_is_tty)
}
