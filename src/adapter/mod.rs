pub mod claude;
pub mod codex;
pub mod codex_runtime;
pub mod omp;
pub mod opencode;
pub mod pi;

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShutdownStatus {
    /// No request in flight.
    #[default]
    NotRequested,
    /// Negotiating with the client; a client exit now is not a hibernation.
    Preparing,
    /// The client was asked to exit; a client exit now is a hibernation.
    Requested,
    /// The client committed to exiting; later input is held for the wake.
    Accepted,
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
    fn resume_target_id(&self) -> Option<&str>;
    fn resume_args(&self) -> crate::Result<Vec<OsString>>;
    fn diagnostics(&self) -> String;
    /// Start hibernating the client. `false` declines; the supervisor re-arms the idle timer.
    fn request_shutdown(&mut self) -> crate::Result<bool>;
    fn shutdown_status(&self) -> ShutdownStatus;
    /// Advance an active request. `quiescent`: no queued or unread input on any
    /// descriptor this iteration. Returns bytes to send to the client PTY.
    fn shutdown_poll(&mut self, quiescent: bool) -> crate::Result<Option<&'static [u8]>>;
    fn cancel_shutdown(&mut self);
    fn disconnected(&self) -> bool {
        false
    }
    fn disconnect_timed_out(&self) -> bool {
        false
    }
    fn accepts_interrupt_exit(&self, _status: &std::process::ExitStatus) -> bool {
        false
    }
    fn set_client_pid(&mut self, _pid: u32) {}
}

pub trait AgentDriver {
    fn program(&self) -> &'static str;
    fn label(&self) -> &'static str;
    fn initial_args(&mut self) -> Vec<OsString>;
    fn launch(&mut self, args: &[OsString]) -> crate::Result<ManagedLaunch>;
    fn resume_hint(&self, args: &[OsString]) -> String;
}

/// What to run for an agent invocation.
pub enum Agent {
    /// Run the real program unchanged; `exec` replaces the supervisor process.
    Unsupervised {
        program: &'static str,
        args: Vec<OsString>,
        exec: bool,
    },
    Supervised(Box<dyn AgentDriver>),
}

pub struct AgentSpec {
    pub name: &'static str,
    pub build: fn(&[OsString], bool) -> crate::Result<Agent>,
    /// A hidden reporter subcommand the agent's own hooks invoke, with its entry point.
    #[allow(clippy::type_complexity)]
    pub reporter: Option<(&'static str, fn() -> crate::Result<()>)>,
}

const AGENTS: &[AgentSpec] = &[
    codex::SPEC,
    claude::SPEC,
    omp::SPEC,
    opencode::SPEC,
    pi::SPEC,
];

pub fn agent(name: &str, args: &[OsString]) -> crate::Result<Agent> {
    let stdin_is_tty = unsafe { libc::isatty(0) == 1 };
    let spec = AGENTS
        .iter()
        .find(|spec| spec.name == name)
        .ok_or_else(|| format!("unsupported agent: {name}"))?;
    (spec.build)(args, stdin_is_tty)
}

/// The reporter subcommand registered under `arg`, if any.
pub fn reporter(arg: &std::ffi::OsStr) -> Option<fn() -> crate::Result<()>> {
    AGENTS
        .iter()
        .filter_map(|spec| spec.reporter)
        .find(|(name, _)| arg == *name)
        .map(|(_, run)| run)
}
