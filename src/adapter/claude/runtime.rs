use super::state::ClaudeState;
use crate::{
    adapter::{AgentRuntime, AgentState, PollFd, ShutdownStatus},
    Result,
};
use std::{
    ffi::OsString,
    os::{fd::AsRawFd, unix::net::UnixDatagram},
    path::PathBuf,
    time::{Duration, Instant, SystemTime},
};
use tempfile::TempDir;

pub(super) const SHUTDOWN_INPUT: &[u8] = b"\x03";
pub(super) const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
pub(super) const SHUTDOWN_INTERVAL: Duration = Duration::from_millis(250);
pub(super) const QUIESCENCE: Duration = Duration::from_secs(10);
pub(super) const MAX_DATAGRAM: usize = 16 * 1024;

pub struct ClaudeRuntime {
    _socket_directory: TempDir,
    socket: UnixDatagram,
    fds: [PollFd; 1],
    state: ClaudeState,
    persistent: Vec<OsString>,
    replayable: bool,
    shutdown_started: Option<Instant>,
    next_shutdown: Instant,
}

impl ClaudeRuntime {
    pub(crate) fn new(
        socket_directory: TempDir,
        socket: UnixDatagram,
        auth: String,
        launch_cwd: PathBuf,
        persistent: Vec<OsString>,
        replayable: bool,
    ) -> Self {
        let fds = [PollFd {
            fd: socket.as_raw_fd(),
            events: libc::POLLIN,
        }];
        Self {
            _socket_directory: socket_directory,
            socket,
            fds,
            state: ClaudeState::new(auth, launch_cwd),
            persistent,
            replayable,
            shutdown_started: None,
            next_shutdown: Instant::now(),
        }
    }
}

impl AgentRuntime for ClaudeRuntime {
    fn fds(&self) -> &[PollFd] {
        &self.fds
    }

    fn pump(&mut self, _revents: &[i16]) -> Result<()> {
        let mut buffer = [0u8; MAX_DATAGRAM];
        loop {
            match self.socket.recv(&mut buffer) {
                Ok(n) => self.state.observe(&buffer[..n]),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        Ok(())
    }

    fn state(&self) -> AgentState {
        self.state.state()
    }

    fn resume_identity(&self) -> Option<&str> {
        self.state.resume_identity()
    }

    fn resume_args(&self) -> Result<Vec<OsString>> {
        let Some(target) = self.state.resume_target() else {
            return Err("no exact Claude resume target is available".into());
        };
        if !self.replayable {
            return Err(
                "Claude launch contains an ambiguous option; hibernation is disabled".into(),
            );
        }
        let mut args = vec![
            OsString::from("--resume"),
            OsString::from(&target.session_id),
        ];
        args.extend(self.persistent.iter().cloned());
        Ok(args)
    }

    fn diagnostics(&self) -> String {
        format!(
            "Claude state={:?} identity={:?} turn={} completed={} background={} ended={}",
            self.state.state(),
            self.state
                .identity
                .as_ref()
                .map(|identity| identity.session_id.as_str()),
            self.state.turn_active,
            self.state.completed_turn,
            self.state.background_blocked,
            self.state.ended,
        )
    }

    fn request_shutdown(&mut self) -> Result<bool> {
        if !self.replayable
            || self.state.state() != AgentState::Idle
            || self.state.resume_target().is_none()
        {
            return Ok(false);
        }
        // Hook payloads are not proof the transcript is flushed; a still transcript is.
        // A `/resume` into a session from another worktree reports a path under the
        // current project directory, where the file does not exist.
        let Some(identity) = self.state.identity.as_ref() else {
            return Ok(false);
        };
        let transcript = match identity.transcript_path.as_deref() {
            Some(path) if path.is_file() => path.to_path_buf(),
            _ => match transcript_root()
                .and_then(|root| locate_transcript(&root, &identity.session_id))
            {
                Some(path) => path,
                None => return Ok(false),
            },
        };
        let Ok(metadata) = std::fs::metadata(&transcript) else {
            return Ok(false);
        };
        if metadata.len() == 0 {
            return Ok(false);
        }
        let settled = metadata.modified().is_ok_and(|modified| {
            SystemTime::now()
                .duration_since(modified)
                .is_ok_and(|age| age >= QUIESCENCE)
        });
        if !settled {
            return Ok(false);
        }
        let now = Instant::now();
        self.shutdown_started = Some(now);
        self.next_shutdown = now;
        Ok(true)
    }

    fn shutdown_status(&self) -> ShutdownStatus {
        if self.shutdown_started.is_some() {
            ShutdownStatus::Requested
        } else {
            ShutdownStatus::Inactive
        }
    }

    fn cancel_shutdown(&mut self) {
        self.shutdown_started = None;
    }

    fn accepts_interrupt_exit(&self, status: &std::process::ExitStatus) -> bool {
        // Claude reports the conventional interrupt code when Ctrl-C reaches it
        // before its TUI enables raw mode. The supervisor accepts it only after
        // a recent user Ctrl-C or a requested shutdown.
        status.code() == Some(130)
    }

    fn shutdown_poll(&mut self, _quiescent: bool) -> Result<Option<&'static [u8]>> {
        let Some(started) = self.shutdown_started else {
            return Ok(None);
        };
        let now = Instant::now();
        if now.duration_since(started) > SHUTDOWN_TIMEOUT {
            return Err(
                "Claude did not exit normally within five seconds; automatic resume cancelled"
                    .into(),
            );
        }
        if now >= self.next_shutdown {
            self.next_shutdown = now + SHUTDOWN_INTERVAL;
            return Ok(Some(SHUTDOWN_INPUT));
        }
        Ok(None)
    }
}

// Claude keeps each conversation under the project directory it started in, so a
// `/resume` from another worktree reports a path that does not exist.
pub(super) fn transcript_root() -> Option<std::path::PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".claude"))
        })
}

pub(super) fn locate_transcript(
    root: &std::path::Path,
    session_id: &str,
) -> Option<std::path::PathBuf> {
    let name = format!("{session_id}.jsonl");
    let projects = root.join("projects");
    std::fs::read_dir(projects)
        .ok()?
        .flatten()
        .map(|entry| entry.path().join(&name))
        .find(|candidate| candidate.is_file())
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
