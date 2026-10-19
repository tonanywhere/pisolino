use super::{codex::Codex, AgentState, PollFd, ResumeTarget, ShutdownAction};
use crate::{
    transport::{Endpoint, Proxy},
    Result,
};
use std::{
    ffi::OsString,
    os::fd::AsRawFd,
    path::PathBuf,
    time::{Duration, Instant},
};

const DISCONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
const SHUTDOWN_INTERVAL: Duration = Duration::from_millis(250);

pub struct CodexRuntime {
    endpoint: Endpoint,
    upstream: PathBuf,
    proxy: Option<Proxy>,
    adapter: Codex,
    fds: [PollFd; 2],
    fd_count: usize,
    disconnected_at: Option<Instant>,
    shutdown_started: Option<Instant>,
    next_shutdown: Instant,
}

impl CodexRuntime {
    pub fn new(
        endpoint: Endpoint,
        upstream: PathBuf,
        persistent: Vec<OsString>,
        permissions: Option<String>,
        workspace_count: usize,
    ) -> Self {
        let mut runtime = Self {
            endpoint,
            upstream,
            proxy: None,
            adapter: Codex::with_config(persistent, permissions, workspace_count),
            fds: [PollFd { fd: -1, events: 0 }; 2],
            fd_count: 0,
            disconnected_at: None,
            shutdown_started: None,
            next_shutdown: Instant::now(),
        };
        runtime.refresh_fds();
        runtime
    }

    fn refresh_fds(&mut self) {
        if let Some(proxy) = &self.proxy {
            for (slot, (fd, events)) in self.fds.iter_mut().zip(proxy.fds()) {
                *slot = PollFd { fd, events };
            }
            self.fd_count = 2;
        } else {
            self.fds[0] = PollFd {
                fd: self.endpoint.listener.as_raw_fd(),
                events: libc::POLLIN,
            };
            self.fd_count = 1;
        }
    }

    pub fn fds(&self) -> &[PollFd] {
        &self.fds[..self.fd_count]
    }

    pub fn pump(&mut self, _revents: &[i16]) -> Result<()> {
        if self.proxy.is_none() {
            if let Some(connected) = self.endpoint.accept(&self.upstream)? {
                self.adapter = self.adapter.reset_connection();
                self.proxy = Some(connected);
                self.disconnected_at = None;
            }
        }
        if let Some(proxy) = &mut self.proxy {
            let adapter = &mut self.adapter;
            proxy.pump(|incoming, message| {
                if let tungstenite::Message::Text(text) = message {
                    if incoming {
                        adapter.observe_server_text(text.as_str());
                    } else {
                        adapter.prepare_client_text(text);
                    }
                } else if matches!(message, tungstenite::Message::Close(_)) {
                    adapter.invalidate();
                }
            })?;
            if proxy.disconnected() && self.disconnected_at.is_none() {
                self.disconnected_at = Some(Instant::now());
            }
        }
        if self.proxy.as_ref().is_some_and(Proxy::disconnected) {
            self.proxy = None;
        }
        self.refresh_fds();
        Ok(())
    }

    pub fn disconnect_timed_out(&self) -> bool {
        self.disconnected_at
            .is_some_and(|at| at.elapsed() >= DISCONNECT_TIMEOUT)
    }

    pub fn disconnected(&self) -> bool {
        self.disconnected_at.is_some()
    }

    pub fn state(&self) -> AgentState {
        self.adapter.state()
    }

    pub fn resume_target(&self) -> Option<&ResumeTarget> {
        self.adapter.resume_target()
    }

    pub fn resume_args(&self) -> Result<Vec<OsString>> {
        self.adapter.resume_args()
    }

    pub fn diagnostics(&self) -> String {
        self.adapter.diagnostics()
    }

    pub fn request_shutdown(&mut self) -> Result<ShutdownAction> {
        if self.shutdown_started.is_some() {
            return Ok(ShutdownAction::WaitForChild);
        }
        let now = Instant::now();
        self.shutdown_started = Some(now);
        self.next_shutdown = now + SHUTDOWN_INTERVAL;
        Ok(ShutdownAction::SendPty(self.adapter.shutdown_input()))
    }

    pub fn cancel_shutdown(&mut self) -> Result<()> {
        self.shutdown_started = None;
        Ok(())
    }

    pub fn shutdown_tick(&mut self) -> Result<Option<&'static [u8]>> {
        let Some(started) = self.shutdown_started else {
            return Ok(None);
        };
        let now = Instant::now();
        if now.duration_since(started) > SHUTDOWN_TIMEOUT {
            return Err(
                "Codex did not exit normally within five seconds; automatic resume cancelled"
                    .into(),
            );
        }
        if now >= self.next_shutdown {
            self.next_shutdown = now + SHUTDOWN_INTERVAL;
            return Ok(Some(self.adapter.shutdown_input()));
        }
        Ok(None)
    }
    pub fn shutdown_started(&self) -> bool {
        self.shutdown_started.is_some()
    }
}
