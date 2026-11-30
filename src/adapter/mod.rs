pub mod claude;
pub mod codex;
pub mod codex_runtime;
pub mod omp;
pub mod opencode;
pub mod pi;

use rustix::event::PollFlags;
use std::{
    ffi::OsString,
    io::{self, IsTerminal},
    os::{fd::BorrowedFd, unix::net::UnixStream},
    path::PathBuf,
};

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

#[derive(Clone, Copy, Debug)]
pub struct PollFd<'a> {
    pub fd: Option<BorrowedFd<'a>>,
    pub events: PollFlags,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShutdownStatus {
    #[default]
    NotRequested,
    Preparing,
    Requested,
    Accepted,
}

pub struct ManagedLaunch {
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    pub runtime: Box<dyn AgentRuntime>,
}

pub trait AgentRuntime {
    fn fds(&self) -> Vec<PollFd<'_>>;
    fn pump(&mut self, revents: &[PollFlags]) -> crate::Result<()>;
    fn state(&self) -> AgentState;
    fn resume_target_id(&self) -> Option<&str>;
    fn resume_args(&self) -> crate::Result<Vec<OsString>>;
    fn diagnostics(&self) -> String;
    fn request_shutdown(&mut self) -> crate::Result<bool>;
    fn shutdown_status(&self) -> ShutdownStatus;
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

pub enum Agent {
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
    let stdin_is_tty = std::io::stdin().is_terminal();
    let spec = AGENTS
        .iter()
        .find(|spec| spec.name == name)
        .ok_or_else(|| format!("unsupported agent: {name}"))?;
    (spec.build)(args, stdin_is_tty)
}

pub(crate) fn peer_pid(stream: &UnixStream) -> io::Result<u32> {
    #[cfg(target_os = "linux")]
    {
        let credentials = rustix::net::sockopt::socket_peercred(stream)?;
        Ok(credentials.pid.as_raw_pid() as u32)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = stream;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "reporter peer credentials are unsupported on this platform",
        ))
    }
}

pub fn reporter(arg: &std::ffi::OsStr) -> Option<fn() -> crate::Result<()>> {
    AGENTS
        .iter()
        .filter_map(|spec| spec.reporter)
        .find(|(name, _)| arg == *name)
        .map(|(_, run)| run)
}
