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
    pub runtime: AgentRuntime,
}

#[allow(clippy::large_enum_variant)]
pub enum AgentRuntime {
    Claude(claude::ClaudeRuntime),
    Codex(codex_runtime::CodexRuntime),
    Omp(omp::OmpRuntime),
}

impl AgentRuntime {
    pub fn fds(&self) -> &[PollFd] {
        match self {
            Self::Claude(runtime) => runtime.fds(),
            Self::Codex(runtime) => runtime.fds(),
            Self::Omp(runtime) => runtime.fds(),
        }
    }
    pub fn pump(&mut self, revents: &[i16]) -> crate::Result<()> {
        match self {
            Self::Claude(runtime) => runtime.pump(revents),
            Self::Codex(runtime) => runtime.pump(revents),
            Self::Omp(runtime) => runtime.pump(revents),
        }
    }
    pub fn disconnected(&self) -> bool {
        match self {
            Self::Claude(runtime) => runtime.disconnected(),
            Self::Codex(runtime) => runtime.disconnected(),
            Self::Omp(runtime) => runtime.disconnected(),
        }
    }
    pub fn disconnect_timed_out(&self) -> bool {
        match self {
            Self::Claude(runtime) => runtime.disconnect_timed_out(),
            Self::Codex(runtime) => runtime.disconnect_timed_out(),
            Self::Omp(runtime) => runtime.disconnect_timed_out(),
        }
    }
    pub fn state(&self) -> AgentState {
        match self {
            Self::Claude(runtime) => runtime.state(),
            Self::Codex(runtime) => runtime.state(),
            Self::Omp(runtime) => runtime.state(),
        }
    }
    pub fn resume_target(&self) -> Option<&ResumeTarget> {
        match self {
            Self::Claude(runtime) => runtime.resume_target(),
            Self::Codex(runtime) => runtime.resume_target(),
            Self::Omp(runtime) => runtime.resume_target(),
        }
    }
    pub fn resume_identity(&self) -> Option<&str> {
        match self {
            Self::Claude(runtime) => runtime.resume_identity(),
            Self::Codex(runtime) => runtime
                .resume_target()
                .map(|target| target.session_id.as_str()),
            Self::Omp(runtime) => runtime.resume_identity(),
        }
    }
    pub fn resume_args(&self) -> crate::Result<Vec<OsString>> {
        match self {
            Self::Claude(runtime) => runtime.resume_args(),
            Self::Codex(runtime) => runtime.resume_args(),
            Self::Omp(runtime) => runtime.resume_args(),
        }
    }
    pub fn diagnostics(&self) -> String {
        match self {
            Self::Claude(runtime) => runtime.diagnostics(),
            Self::Codex(runtime) => runtime.diagnostics(),
            Self::Omp(runtime) => runtime.diagnostics(),
        }
    }
    pub fn request_shutdown(&mut self) -> crate::Result<ShutdownAction> {
        match self {
            Self::Claude(runtime) => runtime.request_shutdown(),
            Self::Codex(runtime) => runtime.request_shutdown(),
            Self::Omp(runtime) => runtime.request_shutdown(),
        }
    }
    pub fn cancel_shutdown(&mut self) -> crate::Result<()> {
        match self {
            Self::Claude(runtime) => runtime.cancel_shutdown(),
            Self::Codex(runtime) => runtime.cancel_shutdown(),
            Self::Omp(runtime) => runtime.cancel_shutdown(),
        }
    }
    pub fn shutdown_tick(&mut self) -> crate::Result<Option<&'static [u8]>> {
        match self {
            Self::Claude(runtime) => runtime.shutdown_tick(),
            Self::Codex(runtime) => runtime.shutdown_tick(),
            Self::Omp(runtime) => runtime.shutdown_tick(),
        }
    }
    pub fn shutdown_pending(&self) -> bool {
        match self {
            Self::Claude(runtime) => runtime.shutdown_started(),
            Self::Codex(runtime) => runtime.shutdown_started(),
            Self::Omp(runtime) => runtime.shutdown_pending(),
        }
    }
    pub fn shutdown_ready(&self) -> bool {
        match self {
            Self::Claude(_) => false,
            Self::Codex(_) => false,
            Self::Omp(runtime) => runtime.shutdown_ready(),
        }
    }
    pub fn commit_shutdown(&mut self) -> bool {
        match self {
            Self::Claude(_) => false,
            Self::Codex(_) => false,
            Self::Omp(runtime) => runtime.commit_shutdown(),
        }
    }
    pub fn shutdown_accepted(&self) -> bool {
        match self {
            Self::Claude(_) => false,
            Self::Codex(_) => false,
            Self::Omp(runtime) => runtime.shutdown_accepted(),
        }
    }

    pub fn shutdown_revoked(&mut self) -> bool {
        match self {
            Self::Claude(_) => false,
            Self::Codex(_) => false,
            Self::Omp(runtime) => runtime.shutdown_revoked(),
        }
    }
    pub fn accepts_interrupt_exit(&self, status: &std::process::ExitStatus) -> bool {
        match self {
            Self::Claude(runtime) => runtime.accepts_interrupt_exit(status),
            Self::Codex(runtime) => runtime.accepts_interrupt_exit(status),
            Self::Omp(_) => false,
        }
    }
    pub fn set_child_pid(&mut self, pid: u32) {
        if let Self::Omp(runtime) = self {
            runtime.set_child_pid(pid);
        }
    }
}

pub trait AgentDriver {
    fn program(&self) -> &'static str;
    fn label(&self) -> &'static str;
    fn initial_args(&mut self) -> Vec<OsString>;
    fn launch(&mut self, args: &[OsString]) -> crate::Result<ManagedLaunch>;
    fn prepare(&mut self, args: &[OsString]) -> crate::Result<()>;
    fn passthrough_args(&self) -> Option<&[OsString]> {
        None
    }
    fn passthrough_exec(&self) -> bool {
        false
    }
}

pub fn driver(name: &str, args: &[OsString]) -> crate::Result<Box<dyn AgentDriver>> {
    match name {
        "codex" => Ok(Box::new(codex::Driver::new(args)?)),
        "claude" => Ok(Box::new(claude::Driver::new(args, unsafe {
            libc::isatty(0) == 1
        })?)),
        "omp" => Ok(Box::new(omp::Driver::new(args, unsafe {
            libc::isatty(0) == 1
        })?)),
        _ => Err(format!("unsupported agent: {name}").into()),
    }
}
