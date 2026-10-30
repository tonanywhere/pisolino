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
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        os::unix::net::{UnixListener, UnixStream},
        sync::mpsc,
        thread,
    };
    use tempfile::tempdir;
    use tungstenite::Message;

    fn serve_socket(stream: UnixStream) {
        let mut socket = tungstenite::accept(stream).unwrap();
        loop {
            match socket.read().unwrap() {
                Message::Text(text) => {
                    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
                    let id = value["id"].clone();
                    let result = if value["method"] == "thread/resume" {
                        let thread = value["params"]["threadId"]
                            .as_str()
                            .unwrap_or("one")
                            .to_owned();
                        json!({
                            "id": id,
                            "result": {
                                "cwd": "/tmp",
                                "thread": {
                                    "id": thread,
                                    "status": {"type": "idle"},
                                    "turns": [1]
                                }
                            }
                        })
                    } else {
                        json!({"id": id, "result": {"data": []}})
                    };
                    socket
                        .send(Message::Text(result.to_string().into()))
                        .unwrap();
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
    }

    fn serve_upstream(path: PathBuf) -> thread::JoinHandle<()> {
        let listener = UnixListener::bind(&path).unwrap();
        thread::spawn(move || {
            for _ in 0..3 {
                let (stream, _) = listener.accept().unwrap();
                thread::spawn(move || serve_socket(stream));
            }
        })
    }

    fn connect(path: PathBuf) -> tungstenite::WebSocket<UnixStream> {
        let stream = UnixStream::connect(path).unwrap();
        tungstenite::client("ws://localhost/rpc", stream).unwrap().0
    }

    fn request(socket: &mut tungstenite::WebSocket<UnixStream>, value: serde_json::Value) {
        socket
            .send(Message::Text(value.to_string().into()))
            .unwrap();
        loop {
            if let Message::Text(text) = socket.read().unwrap() {
                let response: serde_json::Value = serde_json::from_str(&text).unwrap();
                if response["id"] == value["id"] {
                    return;
                }
            }
        }
    }

    fn close(socket: &mut tungstenite::WebSocket<UnixStream>) {
        socket.close(None).unwrap();
        socket.flush().unwrap();
    }

    fn drive(runtime: &mut CodexRuntime, until: impl Fn(&CodexRuntime) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !until(runtime) && Instant::now() < deadline {
            let mut revents = vec![0; runtime.fds().len()];
            revents[0] = libc::POLLIN;
            runtime.pump(&revents).unwrap();
            thread::sleep(Duration::from_millis(1));
        }
        assert!(until(runtime), "timed out driving the proxy");
    }

    #[test]
    fn second_connection_shares_state_while_the_first_stays_open() {
        let directory = tempdir().unwrap();
        let upstream_path = directory.path().join("upstream.sock");
        let upstream = serve_upstream(upstream_path.clone());
        let endpoint = Endpoint::new().unwrap();
        let path = endpoint.path.clone();
        let mut runtime = CodexRuntime::new(
            endpoint,
            upstream_path,
            Vec::new(),
            None,
            /*workspace_count*/ 1,
        );

        let (close_main_tx, close_main_rx) = mpsc::channel();
        let main = {
            let path = path.clone();
            thread::spawn(move || {
                let mut socket = connect(path);
                request(
                    &mut socket,
                    json!({"id": 1, "method": "thread/resume", "params": {"threadId": "one"}}),
                );
                close_main_rx.recv().unwrap();
                close(&mut socket);
            })
        };
        thread::sleep(Duration::from_millis(50));
        assert!(!main.is_finished());
        runtime.pump(&[0]).unwrap();
        assert_eq!(runtime.fds().len(), 1);
        drive(&mut runtime, |runtime| runtime.resume_target().is_some());
        assert_eq!(runtime.resume_target().unwrap().session_id, "one");
        assert_eq!(runtime.fds().len(), 3);

        let (close_picker_tx, close_picker_rx) = mpsc::channel();
        let picker = {
            let path = path.clone();
            thread::spawn(move || {
                let mut socket = connect(path);
                request(
                    &mut socket,
                    json!({"id": 1, "method": "thread/list", "params": {}}),
                );
                close_picker_rx.recv().unwrap();
                close(&mut socket);
            })
        };
        drive(&mut runtime, |runtime| runtime.fds().len() == 5);
        assert_eq!(runtime.resume_target().unwrap().session_id, "one");
        assert!(!runtime.disconnected());

        close_picker_tx.send(()).unwrap();
        drive(&mut runtime, |runtime| runtime.fds().len() == 3);
        assert!(!runtime.disconnected());
        assert_eq!(runtime.resume_target().unwrap().session_id, "one");
        assert_eq!(runtime.state(), AgentState::Idle);

        close_main_tx.send(()).unwrap();
        drive(&mut runtime, |runtime| runtime.disconnected());
        assert_eq!(runtime.state(), AgentState::Unknown);
        main.join().unwrap();
        picker.join().unwrap();

        let (close_reconnect_tx, close_reconnect_rx) = mpsc::channel();
        let reconnect = {
            let path = path.clone();
            thread::spawn(move || {
                let mut socket = connect(path);
                request(
                    &mut socket,
                    json!({"id": 1, "method": "thread/resume", "params": {"threadId": "two"}}),
                );
                close_reconnect_rx.recv().unwrap();
                close(&mut socket);
            })
        };
        drive(&mut runtime, |runtime| {
            runtime
                .resume_target()
                .is_some_and(|target| target.session_id == "two")
        });
        assert_eq!(runtime.resume_target().unwrap().session_id, "two");
        assert_eq!(runtime.fds().len(), 3);
        assert_eq!(runtime.state(), AgentState::Idle);
        close_reconnect_tx.send(()).unwrap();
        drive(&mut runtime, |runtime| runtime.disconnected());
        reconnect.join().unwrap();
        upstream.join().unwrap();
    }

    #[test]
    fn failed_additional_connection_does_not_end_the_session() {
        let directory = tempdir().unwrap();
        let upstream_path = directory.path().join("upstream.sock");
        let listener = UnixListener::bind(&upstream_path).unwrap();
        let upstream = thread::spawn(move || {
            let (first, _) = listener.accept().unwrap();
            thread::spawn(move || serve_socket(first));
            let (second, _) = listener.accept().unwrap();
            drop(second);
            let (third, _) = listener.accept().unwrap();
            thread::spawn(move || serve_socket(third));
        });
        let endpoint = Endpoint::new().unwrap();
        let path = endpoint.path.clone();
        let mut runtime = CodexRuntime::new(
            endpoint,
            upstream_path,
            Vec::new(),
            None,
            /*workspace_count*/ 1,
        );

        let (close_main_tx, close_main_rx) = mpsc::channel();
        let main = {
            let path = path.clone();
            thread::spawn(move || {
                let mut socket = connect(path);
                request(
                    &mut socket,
                    json!({"id": 1, "method": "thread/resume", "params": {"threadId": "one"}}),
                );
                close_main_rx.recv().unwrap();
                close(&mut socket);
            })
        };
        drive(&mut runtime, |runtime| runtime.resume_target().is_some());

        let picker = {
            let path = path.clone();
            thread::spawn(move || {
                let stream = UnixStream::connect(path).unwrap();
                tungstenite::client("ws://localhost/rpc", stream).is_err()
            })
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !picker.is_finished() && Instant::now() < deadline {
            let mut revents = vec![0; runtime.fds().len()];
            revents[0] = libc::POLLIN;
            runtime.pump(&revents).unwrap();
            thread::sleep(Duration::from_millis(1));
        }
        assert!(picker.join().unwrap(), "picker handshake should fail");
        drive(&mut runtime, |runtime| {
            runtime.fds().len() == 3 && runtime.diagnostics().contains("dropped=1")
        });
        assert_eq!(runtime.resume_target().unwrap().session_id, "one");

        close_main_tx.send(()).unwrap();
        drive(&mut runtime, |runtime| runtime.disconnected());
        main.join().unwrap();

        let (close_reconnect_tx, close_reconnect_rx) = mpsc::channel();
        let reconnect = {
            let path = path.clone();
            thread::spawn(move || {
                let mut socket = connect(path);
                request(
                    &mut socket,
                    json!({"id": 1, "method": "thread/resume", "params": {"threadId": "two"}}),
                );
                close_reconnect_rx.recv().unwrap();
                close(&mut socket);
            })
        };
        drive(&mut runtime, |runtime| {
            runtime
                .resume_target()
                .is_some_and(|target| target.session_id == "two")
        });
        assert_eq!(runtime.state(), AgentState::Idle);
        close_reconnect_tx.send(()).unwrap();
        drive(&mut runtime, |runtime| runtime.disconnected());
        reconnect.join().unwrap();
        upstream.join().unwrap();
    }

    #[test]
    fn clean_close_wins_over_a_failed_connection_in_one_pump() {
        use std::io::Write;

        let directory = tempdir().unwrap();
        let upstream_path = directory.path().join("upstream.sock");
        let listener = UnixListener::bind(&upstream_path).unwrap();
        let upstream = thread::spawn(move || {
            let (first, _) = listener.accept().unwrap();
            thread::spawn(move || serve_socket(first));
            let (second, _) = listener.accept().unwrap();
            thread::spawn(move || {
                let mut socket = tungstenite::accept(second).unwrap();
                let _ = socket.read();
            });
        });
        let endpoint = Endpoint::new().unwrap();
        let path = endpoint.path.clone();
        let mut runtime = CodexRuntime::new(
            endpoint,
            upstream_path,
            Vec::new(),
            None,
            /*workspace_count*/ 1,
        );

        let (close_main_tx, close_main_rx) = mpsc::channel();
        let (main_closed_tx, main_closed_rx) = mpsc::channel();
        let main = {
            let path = path.clone();
            thread::spawn(move || {
                let mut socket = connect(path);
                request(
                    &mut socket,
                    json!({"id": 1, "method": "thread/resume", "params": {"threadId": "one"}}),
                );
                close_main_rx.recv().unwrap();
                close(&mut socket);
                main_closed_tx.send(()).unwrap();
            })
        };
        drive(&mut runtime, |runtime| runtime.resume_target().is_some());

        let (write_picker_tx, write_picker_rx) = mpsc::channel();
        let (picker_written_tx, picker_written_rx) = mpsc::channel();
        let (release_picker_tx, release_picker_rx) = mpsc::channel();
        let picker = {
            let path = path.clone();
            thread::spawn(move || {
                let stream = UnixStream::connect(path).unwrap();
                let (mut socket, _) = tungstenite::client("ws://localhost/rpc", stream).unwrap();
                write_picker_rx.recv().unwrap();
                socket.get_mut().write_all(&[0x81, 0x01, b'x']).unwrap();
                picker_written_tx.send(()).unwrap();
                release_picker_rx.recv().unwrap();
            })
        };
        drive(&mut runtime, |runtime| runtime.fds().len() == 5);
        close_main_tx.send(()).unwrap();
        write_picker_tx.send(()).unwrap();
        main_closed_rx.recv().unwrap();
        picker_written_rx.recv().unwrap();
        let mut revents = vec![0; runtime.fds().len()];
        revents[0] = libc::POLLIN;
        assert!(runtime.pump(&revents).is_ok());
        assert!(runtime.disconnected());
        release_picker_tx.send(()).unwrap();
        main.join().unwrap();
        picker.join().unwrap();
        upstream.join().unwrap();
    }

    #[test]
    fn listener_error_is_fatal() {
        let endpoint = Endpoint::new().unwrap();
        let mut runtime =
            CodexRuntime::new(endpoint, PathBuf::from("/nonexistent"), Vec::new(), None, 1);
        assert!(runtime.pump(&[libc::POLLERR]).is_err());
    }

    #[test]
    fn interrupt_exit_accepts_both_interrupt_shapes() {
        use std::os::unix::process::ExitStatusExt;
        let endpoint = Endpoint::new().unwrap();
        let runtime =
            CodexRuntime::new(endpoint, PathBuf::from("/nonexistent"), Vec::new(), None, 1);
        assert!(runtime.accepts_interrupt_exit(&std::process::ExitStatus::from_raw(130 << 8)));
        // A shutdown request can reach the client as a real signal after it
        // restores cooked mode, so the signalled shape counts too.
        assert!(runtime.accepts_interrupt_exit(&std::process::ExitStatus::from_raw(libc::SIGINT)));
        assert!(!runtime.accepts_interrupt_exit(&std::process::ExitStatus::from_raw(0)));
        assert!(!runtime.accepts_interrupt_exit(&std::process::ExitStatus::from_raw(1 << 8)));
    }

    #[test]
    fn accepts_one_connection_per_pump() {
        let directory = tempdir().unwrap();
        let upstream_path = directory.path().join("upstream.sock");
        let listener = UnixListener::bind(&upstream_path).unwrap();
        let upstream = thread::spawn(move || {
            for _ in 0..2 {
                let (stream, _) = listener.accept().unwrap();
                thread::spawn(move || serve_socket(stream));
            }
        });
        let endpoint = Endpoint::new().unwrap();
        let path = endpoint.path.clone();
        let mut runtime = CodexRuntime::new(
            endpoint,
            upstream_path,
            Vec::new(),
            None,
            /*workspace_count*/ 1,
        );

        let (a_connected_tx, a_connected_rx) = mpsc::channel();
        let (a_release_tx, a_release_rx) = mpsc::channel();
        let a = {
            let path = path.clone();
            thread::spawn(move || {
                let stream = UnixStream::connect(path).unwrap();
                a_connected_tx.send(()).unwrap();
                let (mut socket, _) = tungstenite::client("ws://localhost/rpc", stream).unwrap();
                a_release_rx.recv().unwrap();
                close(&mut socket);
            })
        };
        let (b_connected_tx, b_connected_rx) = mpsc::channel();
        let (b_release_tx, b_release_rx) = mpsc::channel();
        let b = {
            let path = path.clone();
            thread::spawn(move || {
                let stream = UnixStream::connect(path).unwrap();
                b_connected_tx.send(()).unwrap();
                let (mut socket, _) = tungstenite::client("ws://localhost/rpc", stream).unwrap();
                b_release_rx.recv().unwrap();
                close(&mut socket);
            })
        };
        a_connected_rx.recv().unwrap();
        b_connected_rx.recv().unwrap();
        let mut revents = vec![0; runtime.fds().len()];
        revents[0] = libc::POLLIN;
        runtime.pump(&revents).unwrap();
        // One queued connection starts its handshake per pump; the second stays
        // queued instead of delaying the first.
        assert_eq!(runtime.fds().len(), 2);
        drive(&mut runtime, |runtime| runtime.fds().len() == 5);
        a_release_tx.send(()).unwrap();
        b_release_tx.send(()).unwrap();
        a.join().unwrap();
        b.join().unwrap();
        drive(&mut runtime, |runtime| runtime.disconnected());
        upstream.join().unwrap();
    }

    #[test]
    fn stalled_handshake_does_not_block_the_event_loop() {
        let directory = tempdir().unwrap();
        let upstream_path = directory.path().join("upstream.sock");
        let listener = UnixListener::bind(&upstream_path).unwrap();
        let upstream = thread::spawn(move || {
            for _ in 0..2 {
                let (stream, _) = listener.accept().unwrap();
                thread::spawn(move || serve_socket(stream));
            }
        });
        let endpoint = Endpoint::new().unwrap();
        let path = endpoint.path.clone();
        let mut runtime = CodexRuntime::new(endpoint, upstream_path, Vec::new(), None, 1);

        let (close_main_tx, close_main_rx) = mpsc::channel();
        let main = {
            let path = path.clone();
            thread::spawn(move || {
                let mut socket = connect(path);
                request(
                    &mut socket,
                    json!({"id": 1, "method": "thread/resume", "params": {"threadId": "one"}}),
                );
                close_main_rx.recv().unwrap();
                close(&mut socket);
            })
        };
        drive(&mut runtime, |runtime| runtime.resume_target().is_some());

        // The picker connects but never sends its WebSocket handshake.
        let (picker_connected_tx, picker_connected_rx) = mpsc::channel();
        let (release_picker_tx, release_picker_rx) = mpsc::channel();
        let picker = {
            let path = path.clone();
            thread::spawn(move || {
                let stream = UnixStream::connect(path).unwrap();
                picker_connected_tx.send(()).unwrap();
                release_picker_rx.recv().unwrap();
                drop(stream);
            })
        };
        picker_connected_rx.recv().unwrap();
        let started = Instant::now();
        let mut revents = vec![0; runtime.fds().len()];
        revents[0] = libc::POLLIN;
        runtime.pump(&revents).unwrap();
        assert!(
            started.elapsed() < Duration::from_millis(250),
            "pump waited for the handshake: {:?}",
            started.elapsed()
        );
        // Listener, the pending handshake, and the main connection's pair.
        assert_eq!(runtime.fds().len(), 4);

        // The stalled handshake is dropped on its own bound while the session
        // stays connected.
        drive(&mut runtime, |runtime| {
            runtime.diagnostics().contains("dropped=1")
        });
        assert_eq!(runtime.fds().len(), 3);
        assert_eq!(runtime.state(), AgentState::Idle);

        release_picker_tx.send(()).unwrap();
        close_main_tx.send(()).unwrap();
        drive(&mut runtime, |runtime| runtime.disconnected());
        main.join().unwrap();
        picker.join().unwrap();
        upstream.join().unwrap();
    }

    #[test]
    fn protocol_error_on_additional_connection_does_not_end_the_session() {
        use std::io::Write;

        let directory = tempdir().unwrap();
        let upstream_path = directory.path().join("upstream.sock");
        let listener = UnixListener::bind(&upstream_path).unwrap();
        let upstream = thread::spawn(move || {
            let (first, _) = listener.accept().unwrap();
            thread::spawn(move || serve_socket(first));
            let (second, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(second).unwrap();
            let _ = socket.read();
        });
        let endpoint = Endpoint::new().unwrap();
        let path = endpoint.path.clone();
        let mut runtime = CodexRuntime::new(
            endpoint,
            upstream_path,
            Vec::new(),
            None,
            /*workspace_count*/ 1,
        );

        let (close_main_tx, close_main_rx) = mpsc::channel();
        let main = {
            let path = path.clone();
            thread::spawn(move || {
                let mut socket = connect(path);
                request(
                    &mut socket,
                    json!({"id": 1, "method": "thread/resume", "params": {"threadId": "one"}}),
                );
                close_main_rx.recv().unwrap();
                close(&mut socket);
            })
        };
        drive(&mut runtime, |runtime| runtime.resume_target().is_some());

        let (picker_ready_tx, picker_ready_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let picker = thread::spawn(move || {
            let stream = UnixStream::connect(path).unwrap();
            let (mut socket, _) = tungstenite::client("ws://localhost/rpc", stream).unwrap();
            // Clients must mask frames; an unmasked frame is a protocol error.
            socket.get_mut().write_all(&[0x81, 0x01, b'x']).unwrap();
            picker_ready_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });
        drive(&mut runtime, |runtime| runtime.fds().len() == 5);
        picker_ready_rx.recv().unwrap();
        drive(&mut runtime, |runtime| runtime.fds().len() == 3);
        assert!(
            !picker.is_finished(),
            "picker should still be open when its proxy is dropped"
        );
        assert!(!runtime.disconnected());
        assert_eq!(runtime.resume_target().unwrap().session_id, "one");
        assert_eq!(runtime.state(), AgentState::Idle);

        release_tx.send(()).unwrap();
        picker.join().unwrap();
        close_main_tx.send(()).unwrap();
        drive(&mut runtime, |runtime| runtime.disconnected());
        main.join().unwrap();
        upstream.join().unwrap();
    }

    #[test]
    fn sole_connection_protocol_error_is_fatal() {
        use std::io::Write;

        let directory = tempdir().unwrap();
        let upstream_path = directory.path().join("upstream.sock");
        let listener = UnixListener::bind(&upstream_path).unwrap();
        let upstream = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            let _ = socket.read();
        });
        let endpoint = Endpoint::new().unwrap();
        let path = endpoint.path.clone();
        let mut runtime = CodexRuntime::new(
            endpoint,
            upstream_path,
            Vec::new(),
            None,
            /*workspace_count*/ 1,
        );

        let (release_tx, release_rx) = mpsc::channel();
        let client = thread::spawn(move || {
            let stream = UnixStream::connect(path).unwrap();
            let (mut socket, _) = tungstenite::client("ws://localhost/rpc", stream).unwrap();
            socket.get_mut().write_all(&[0x81, 0x01, b'x']).unwrap();
            release_rx.recv().unwrap();
        });
        drive(&mut runtime, |runtime| runtime.fds().len() == 3);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut failure = None;
        while failure.is_none() && Instant::now() < deadline {
            let mut revents = vec![0; runtime.fds().len()];
            revents[0] = libc::POLLIN;
            failure = runtime.pump(&revents).err();
            thread::sleep(Duration::from_millis(1));
        }
        assert!(failure.is_some(), "sole protocol error must be fatal");
        release_tx.send(()).unwrap();
        client.join().unwrap();
        upstream.join().unwrap();
    }

    #[test]
    fn first_connection_handshake_failure_is_fatal() {
        let directory = tempdir().unwrap();
        let upstream_path = directory.path().join("upstream.sock");
        let listener = UnixListener::bind(&upstream_path).unwrap();
        let upstream = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            drop(stream);
        });
        let endpoint = Endpoint::new().unwrap();
        let path = endpoint.path.clone();
        let mut runtime = CodexRuntime::new(
            endpoint,
            upstream_path,
            Vec::new(),
            None,
            /*workspace_count*/ 1,
        );

        let client = thread::spawn(move || {
            let stream = UnixStream::connect(path).unwrap();
            tungstenite::client("ws://localhost/rpc", stream).is_err()
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut failure = None;
        while failure.is_none() && Instant::now() < deadline {
            let mut revents = vec![0; runtime.fds().len()];
            revents[0] = libc::POLLIN;
            failure = runtime.pump(&revents).err();
            thread::sleep(Duration::from_millis(1));
        }
        assert!(failure.is_some(), "first handshake failure must be fatal");
        assert!(client.join().unwrap());
        upstream.join().unwrap();
    }

    #[test]
    fn two_connection_failures_in_one_pump_are_fatal() {
        use std::{
            io::Write,
            sync::{Arc, Barrier},
        };

        let directory = tempdir().unwrap();
        let upstream_path = directory.path().join("upstream.sock");
        let listener = UnixListener::bind(&upstream_path).unwrap();
        let upstream = thread::spawn(move || {
            for _ in 0..2 {
                let (stream, _) = listener.accept().unwrap();
                thread::spawn(move || {
                    let mut socket = tungstenite::accept(stream).unwrap();
                    let _ = socket.read();
                });
            }
        });
        let endpoint = Endpoint::new().unwrap();
        let path = endpoint.path.clone();
        let mut runtime = CodexRuntime::new(
            endpoint,
            upstream_path,
            Vec::new(),
            None,
            /*workspace_count*/ 1,
        );

        let barrier = Arc::new(Barrier::new(3));
        let (written_a_tx, written_a_rx) = mpsc::channel();
        let (written_b_tx, written_b_rx) = mpsc::channel();
        let (release_a_tx, release_a_rx) = mpsc::channel();
        let (release_b_tx, release_b_rx) = mpsc::channel();
        let client_a = {
            let path = path.clone();
            let barrier = barrier.clone();
            thread::spawn(move || {
                let stream = UnixStream::connect(path).unwrap();
                let (mut socket, _) = tungstenite::client("ws://localhost/rpc", stream).unwrap();
                barrier.wait();
                socket.get_mut().write_all(&[0x81, 0x01, b'a']).unwrap();
                written_a_tx.send(()).unwrap();
                release_a_rx.recv().unwrap();
            })
        };
        let client_b = {
            let path = path.clone();
            let barrier = barrier.clone();
            thread::spawn(move || {
                let stream = UnixStream::connect(path).unwrap();
                let (mut socket, _) = tungstenite::client("ws://localhost/rpc", stream).unwrap();
                barrier.wait();
                socket.get_mut().write_all(&[0x81, 0x01, b'b']).unwrap();
                written_b_tx.send(()).unwrap();
                release_b_rx.recv().unwrap();
            })
        };
        drive(&mut runtime, |runtime| runtime.fds().len() == 5);
        barrier.wait();
        written_a_rx.recv().unwrap();
        written_b_rx.recv().unwrap();
        let mut revents = vec![0; runtime.fds().len()];
        revents[0] = libc::POLLIN;
        assert!(
            runtime.pump(&revents).is_err(),
            "two connection failures in one pump must be fatal"
        );
        release_a_tx.send(()).unwrap();
        release_b_tx.send(()).unwrap();
        client_a.join().unwrap();
        client_b.join().unwrap();
        upstream.join().unwrap();
    }
}
