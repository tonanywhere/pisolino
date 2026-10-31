use super::{codex::Codex, AgentRuntime, AgentState, PollFd, ResumeTarget, ShutdownAction};
use crate::{
    transport::{bridge, Endpoint, Proxy},
    Result,
};
use std::{
    ffi::OsString,
    io::Write,
    os::{fd::AsRawFd, unix::net::UnixStream},
    path::PathBuf,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const DISCONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
const SHUTDOWN_INTERVAL: Duration = Duration::from_millis(250);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(2);
const ADDITIONAL_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(1);
/// A stalled peer would otherwise queue connections forever while each
/// handshake thread stays blocked for its timeout.
const MAX_PENDING_HANDSHAKES: usize = 8;

pub struct CodexRuntime {
    endpoint: Endpoint,
    upstream: PathBuf,
    proxies: Vec<Connection>,
    handshakes: Vec<Handshake>,
    next_connection: u64,
    adapter: Codex,
    fds: Vec<PollFd>,
    dropped: usize,
    disconnected_at: Option<Instant>,
    shutdown_started: Option<Instant>,
    next_shutdown: Instant,
}

struct Connection {
    id: u64,
    proxy: Proxy,
}

struct Handshake {
    /// Read end of the pair the handshake thread writes to when it finishes.
    notify: UnixStream,
    result: mpsc::Receiver<std::result::Result<Proxy, String>>,
    /// Accepted while no connection was active: its failure ends the session.
    initial: bool,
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
            proxies: Vec::new(),
            handshakes: Vec::new(),
            next_connection: 0,
            adapter: Codex::with_config(persistent, permissions, workspace_count),
            fds: Vec::new(),
            dropped: 0,
            disconnected_at: None,
            shutdown_started: None,
            next_shutdown: Instant::now(),
        };
        runtime.refresh_fds();
        runtime
    }

    fn refresh_fds(&mut self) {
        self.fds.clear();
        self.fds.push(PollFd {
            fd: self.endpoint.listener.as_raw_fd(),
            events: if self.handshakes.len() < MAX_PENDING_HANDSHAKES {
                libc::POLLIN
            } else {
                0
            },
        });
        for handshake in &self.handshakes {
            self.fds.push(PollFd {
                fd: handshake.notify.as_raw_fd(),
                events: libc::POLLIN,
            });
        }
        for connection in &self.proxies {
            self.fds.extend(
                connection
                    .proxy
                    .fds()
                    .into_iter()
                    .map(|(fd, events)| PollFd { fd, events }),
            );
        }
    }

    fn spawn_handshake(
        &mut self,
        downstream: UnixStream,
        downstream_timeout: Duration,
        upstream_timeout: Duration,
        initial: bool,
    ) {
        let Ok((notify, signal)) = UnixStream::pair() else {
            return;
        };
        if notify.set_nonblocking(true).is_err() {
            return;
        }
        let upstream = self.upstream.clone();
        let (sender, result) = mpsc::channel();
        thread::spawn(move || {
            let bridged = bridge(downstream, &upstream, downstream_timeout, upstream_timeout)
                .map_err(|error| error.to_string());
            let _ = sender.send(bridged);
            // Wakes the event loop; the payload is irrelevant.
            let mut signal = signal;
            let _ = signal.write_all(&[0]);
        });
        self.handshakes.push(Handshake {
            notify,
            result,
            initial,
        });
    }
}

impl AgentRuntime for CodexRuntime {
    fn fds(&self) -> &[PollFd] {
        &self.fds
    }

    /// `revents` mirrors `fds()`: the listener first, then one entry per
    /// pending handshake, then two per connection. An empty slice is allowed
    /// when the client already exited.
    fn pump(&mut self, revents: &[i16]) -> Result<()> {
        debug_assert!(revents.is_empty() || revents.len() == self.fds.len());
        let mut failure: Option<Box<dyn std::error::Error>> = None;
        let mut failed = Vec::new();
        for connection in &mut self.proxies {
            if connection.proxy.disconnected() {
                continue;
            }
            let id = connection.id;
            let adapter = &mut self.adapter;
            if let Err(error) = connection.proxy.pump(|incoming, message| {
                if let tungstenite::Message::Text(text) = message {
                    if incoming {
                        adapter.observe_server_text_from(id, text.as_str());
                    } else {
                        adapter.prepare_client_text_from(id, text);
                    }
                }
            }) {
                self.dropped = self.dropped.saturating_add(1);
                crate::debug::emit(&format!("dropped Codex connection {id}: {error}"));
                if failure.is_none() {
                    failure = Some(error);
                }
                failed.push(id);
            }
        }
        let was_connected = !self.proxies.is_empty();
        let mut closed = Vec::new();
        let mut clean_close = false;
        self.proxies.retain(|connection| {
            if failed.contains(&connection.id) {
                closed.push(connection.id);
                false
            } else if connection.proxy.disconnected() {
                clean_close = true;
                closed.push(connection.id);
                false
            } else {
                true
            }
        });
        for id in closed {
            self.adapter.forget_connection(id);
        }
        if self.proxies.is_empty() {
            if let Some(error) = failure {
                if !clean_close {
                    return Err(error);
                }
            }
            if was_connected && self.disconnected_at.is_none() {
                self.disconnected_at = Some(Instant::now());
            }
            if was_connected {
                self.adapter.invalidate();
            }
        } else {
            self.disconnected_at = None;
        }
        // A handshake finishes on its own thread; install or drop it here so
        // the event loop never waits on a stalled peer.
        let mut completed = Vec::new();
        let mut initial_failure = None;
        let mut retained = Vec::new();
        for handshake in std::mem::take(&mut self.handshakes) {
            match handshake.result.try_recv() {
                Ok(Ok(proxy)) => completed.push(proxy),
                Ok(Err(error)) => {
                    if handshake.initial {
                        initial_failure = Some(error);
                    } else {
                        self.dropped = self.dropped.saturating_add(1);
                        crate::debug::emit(&format!("dropped Codex connection handshake: {error}"));
                    }
                }
                Err(mpsc::TryRecvError::Empty) => retained.push(handshake),
                Err(mpsc::TryRecvError::Disconnected) => {
                    let error = "Codex connection handshake stopped".to_string();
                    if handshake.initial {
                        initial_failure = Some(error);
                    } else {
                        self.dropped = self.dropped.saturating_add(1);
                    }
                }
            }
        }
        self.handshakes = retained;
        for proxy in completed {
            if self.proxies.is_empty() {
                self.adapter = self.adapter.reset_connection();
            }
            let id = self.next_connection;
            self.next_connection += 1;
            self.proxies.push(Connection { id, proxy });
            self.disconnected_at = None;
        }
        if let Some(error) = initial_failure {
            if self.proxies.is_empty() {
                return Err(error.into());
            }
            self.dropped = self.dropped.saturating_add(1);
        }
        // Codex opens a second connection for the in-TUI resume picker while
        // the main session stays connected.
        if revents.first().is_some_and(|events| {
            events & (libc::POLLIN | libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
        }) {
            if let Some(downstream) = self.endpoint.accept()? {
                // Accept one connection per pump so queued connections cannot
                // starve the event loop.
                let initial = self.proxies.is_empty();
                let (downstream_timeout, upstream_timeout) = if initial {
                    (HANDSHAKE_TIMEOUT, HANDSHAKE_TIMEOUT)
                } else {
                    (ADDITIONAL_HANDSHAKE_TIMEOUT, HANDSHAKE_TIMEOUT)
                };
                self.spawn_handshake(downstream, downstream_timeout, upstream_timeout, initial);
            } else if revents
                .first()
                .is_some_and(|events| events & (libc::POLLERR | libc::POLLNVAL) != 0)
            {
                return Err("Codex listener reported an error".into());
            }
        }
        self.refresh_fds();
        Ok(())
    }

    fn disconnect_timed_out(&self) -> bool {
        self.disconnected_at
            .is_some_and(|at| at.elapsed() >= DISCONNECT_TIMEOUT)
    }

    fn disconnected(&self) -> bool {
        self.disconnected_at.is_some()
    }

    fn state(&self) -> AgentState {
        self.adapter.state()
    }

    fn resume_target(&self) -> Option<&ResumeTarget> {
        self.adapter.resume_target()
    }

    fn resume_identity(&self) -> Option<&str> {
        self.adapter
            .resume_target()
            .map(|target| target.session_id.as_str())
    }

    fn resume_args(&self) -> Result<Vec<OsString>> {
        self.adapter.resume_args()
    }

    fn diagnostics(&self) -> String {
        format!("{} dropped={}", self.adapter.diagnostics(), self.dropped)
    }

    fn request_shutdown(&mut self) -> Result<ShutdownAction> {
        if self.shutdown_started.is_some() {
            return Ok(ShutdownAction::WaitForChild);
        }
        let now = Instant::now();
        self.shutdown_started = Some(now);
        self.next_shutdown = now + SHUTDOWN_INTERVAL;
        Ok(ShutdownAction::SendPty(self.adapter.shutdown_input()))
    }

    fn cancel_shutdown(&mut self) -> Result<()> {
        self.shutdown_started = None;
        Ok(())
    }
    fn accepts_interrupt_exit(&self, status: &std::process::ExitStatus) -> bool {
        // A shutdown request that lands after the TUI restores cooked mode
        // becomes a real interrupt; the supervisor only accepts it after a
        // recent user Ctrl-C or a requested shutdown.
        use std::os::unix::process::ExitStatusExt;
        status.code() == Some(130) || status.signal() == Some(libc::SIGINT)
    }

    fn shutdown_tick(&mut self) -> Result<Option<&'static [u8]>> {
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
    fn shutdown_pending(&self) -> bool {
        self.shutdown_started.is_some()
    }
}

#[cfg(test)]
#[path = "codex_runtime_tests.rs"]
mod tests;
