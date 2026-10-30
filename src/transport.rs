pub(crate) mod stream;

use crate::{
    interrupt::{retry, InterruptSafe},
    Result,
};
use std::{
    io,
    os::{
        fd::{AsRawFd, RawFd},
        unix::net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tungstenite::{
    protocol::{Role, WebSocketConfig},
    Message, WebSocket,
};

use self::stream::{peek_unix_stream, BoundedStream};

// Codex startup catalogs can exceed 13 MiB; retain the protocol's 64 MiB cap.
const BUFFER_LIMIT: usize = 64 * 1024 * 1024;
const RECLAIM_THRESHOLD: usize = 64 * 1024;

type Socket = WebSocket<BoundedStream<InterruptSafe<UnixStream>>>;

pub struct Endpoint {
    _directory: TempDir,
    pub path: PathBuf,
    pub listener: UnixListener,
}

impl Endpoint {
    pub fn new() -> Result<Self> {
        let directory = tempfile::Builder::new().prefix("pisolino-").tempdir()?;
        let path = directory.path().join("rpc.sock");
        let listener = UnixListener::bind(&path)?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            _directory: directory,
            path,
            listener,
        })
    }
    /// Hands back the queued connection without completing its WebSocket
    /// handshake. Handshakes run off the event loop because a stalled peer can
    /// hold both sockets for seconds.
    pub fn accept(&self) -> io::Result<Option<UnixStream>> {
        match self.listener.accept() {
            Ok((stream, _)) => Ok(Some(stream)),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}

fn connect_upstream(upstream: &Path, timeout: Duration) -> io::Result<UnixStream> {
    // A stalled connect cannot be interrupted from this thread, so run it on a
    // helper and bound the wait. The helper stays blocked until the server
    // answers, then exits.
    let (sender, receiver) = std::sync::mpsc::channel();
    let path = upstream.to_path_buf();
    std::thread::spawn(move || {
        let _ = sender.send(retry(|| UnixStream::connect(&path)));
    });
    match receiver.recv_timeout(timeout) {
        Ok(result) => result,
        Err(_) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "upstream connect timed out",
        )),
    }
}

pub(crate) fn bridge(
    downstream: UnixStream,
    upstream: &Path,
    downstream_timeout: Duration,
    upstream_timeout: Duration,
) -> Result<Proxy> {
    let deadline = Instant::now() + downstream_timeout + upstream_timeout;
    let connect_timeout = deadline
        .saturating_duration_since(Instant::now())
        .min(upstream_timeout);
    let server = BoundedStream::new_with_peek(
        InterruptSafe(connect_upstream(upstream, connect_timeout)?),
        peek_unix_stream,
    );
    let downstream = BoundedStream::new_with_peek(InterruptSafe(downstream), peek_unix_stream);
    server.set_read_timeout(Some(upstream_timeout))?;
    server.set_write_timeout(Some(upstream_timeout))?;
    downstream.set_read_timeout(Some(downstream_timeout))?;
    downstream.set_write_timeout(Some(downstream_timeout))?;
    // A trickling peer can stretch per-read timeouts indefinitely. Shut both
    // sockets down at one total deadline; the clones keep the fds alive until
    // the watchdog exits.
    let remaining = deadline.saturating_duration_since(Instant::now());
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let timed_out = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watchdog_flag = timed_out.clone();
    let watch_downstream = downstream.try_clone()?;
    let watch_server = server.try_clone()?;
    let watchdog = std::thread::spawn(move || {
        if done_rx.recv_timeout(remaining).is_err() {
            watchdog_flag.store(true, std::sync::atomic::Ordering::SeqCst);
            let _ = watch_downstream.shutdown(std::net::Shutdown::Both);
            let _ = watch_server.shutdown(std::net::Shutdown::Both);
        }
    });
    let result = (|| -> Result<Proxy> {
        let config = WebSocketConfig::default()
            .read_buffer_size(4 * 1024)
            .max_message_size(Some(BUFFER_LIMIT))
            .max_frame_size(Some(BUFFER_LIMIT))
            .write_buffer_size(0)
            .max_write_buffer_size(BUFFER_LIMIT + 65536);
        let (mut upstream, response) =
            tungstenite::client::client_with_config("ws://localhost/rpc", server, Some(config))?;
        let mut downstream = tungstenite::accept_hdr_with_config(
            downstream,
            move |_: &tungstenite::handshake::server::Request,
                  mut reply: tungstenite::handshake::server::Response| {
                // Preserve Codex's advertised frame cap across the local bridge.
                let key = "x-codex-websocket-max-unfragmented-message-bytes";
                if let Some(value) = response.headers().get(key) {
                    reply.headers_mut().insert(key, value.clone());
                }
                Ok(reply)
            },
            Some(config),
        )?;
        for socket in [&downstream, &upstream] {
            socket.get_ref().set_read_timeout(None)?;
            socket.get_ref().set_write_timeout(None)?;
            socket.get_ref().set_nonblocking(true)?;
        }
        downstream.get_mut().begin_frames();
        upstream.get_mut().begin_frames();
        Ok(Proxy {
            downstream: SocketSlot::new(downstream, Role::Server),
            upstream: SocketSlot::new(upstream, Role::Client),
            downstream_closed: false,
            upstream_closed: false,
            downstream_pending: false,
            upstream_pending: false,
            downstream_read_uncertain: false,
            upstream_read_uncertain: false,
            trim_pending: false,
        })
    })();
    let _ = done_tx.send(());
    let _ = watchdog.join();
    if timed_out.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("Codex handshake deadline exceeded".into());
    }
    result
}

pub(crate) struct SocketSlot {
    socket: Option<Socket>,
    role: Role,
    needs_reclaim: bool,
}

impl SocketSlot {
    fn new(socket: Socket, role: Role) -> Self {
        Self {
            socket: Some(socket),
            role,
            needs_reclaim: false,
        }
    }

    fn get(&self) -> &Socket {
        self.socket.as_ref().expect("socket slot is occupied")
    }

    fn get_mut(&mut self) -> &mut Socket {
        self.socket.as_mut().expect("socket slot is occupied")
    }

    fn mark_reclaim(&mut self) {
        self.needs_reclaim = true;
    }

    fn reclaim(&mut self) -> bool {
        if !self.needs_reclaim {
            return false;
        }
        let Some(socket) = self.socket.take() else {
            return false;
        };
        let config = *socket.get_config();
        let stream = socket.into_inner();
        self.socket = Some(Socket::from_raw_socket(stream, self.role, Some(config)));
        self.get_mut().get_mut().clear_large_frame_seen();
        self.needs_reclaim = false;
        true
    }
    fn needs_reclaim(&self) -> bool {
        self.needs_reclaim
    }

    pub(crate) fn get_ref(&self) -> &BoundedStream<InterruptSafe<UnixStream>> {
        self.get().get_ref()
    }
}

pub struct Proxy {
    pub(crate) downstream: SocketSlot,
    pub(crate) upstream: SocketSlot,
    downstream_closed: bool,
    upstream_closed: bool,
    pub(crate) downstream_pending: bool,
    upstream_pending: bool,
    downstream_read_uncertain: bool,
    upstream_read_uncertain: bool,
    trim_pending: bool,
}

impl Proxy {
    pub fn disconnected(&self) -> bool {
        self.downstream_closed || self.upstream_closed
    }
    pub fn fds(&self) -> [(RawFd, i16); 2] {
        [
            (
                if self.downstream_closed {
                    -1
                } else {
                    self.downstream.get_ref().as_raw_fd()
                },
                if self.downstream_closed {
                    0
                } else {
                    libc::POLLIN
                } | if self.downstream_pending {
                    libc::POLLOUT
                } else {
                    0
                },
            ),
            (
                if self.upstream_closed {
                    -1
                } else {
                    self.upstream.get_ref().as_raw_fd()
                },
                if self.upstream_closed {
                    0
                } else {
                    libc::POLLIN
                } | if self.upstream_pending {
                    libc::POLLOUT
                } else {
                    0
                },
            ),
        ]
    }
    pub fn pump(&mut self, mut observe: impl FnMut(bool, &mut Message)) -> Result<()> {
        if self.downstream_pending && !self.downstream_closed {
            self.downstream_pending = flush(self.downstream.get_mut())?;
            if !self.downstream_pending {
                self.reclaim(false);
            }
        }
        if self.upstream_pending && !self.upstream_closed {
            self.upstream_pending = flush(self.upstream.get_mut())?;
            if !self.upstream_pending {
                self.reclaim(true);
            }
        }
        self.trim_released_storage();
        for incoming in [false, true] {
            for _ in 0..64 {
                if (incoming && (self.upstream_closed || self.downstream_pending))
                    || (!incoming && (self.downstream_closed || self.upstream_pending))
                {
                    break;
                }
                let delivered = self.socket(incoming).get_ref().delivered();
                let read = self.socket_mut(incoming).read();
                self.mark_reclaim_if_large_frame(incoming);
                let mut message = match read {
                    Ok(message) => {
                        *self.read_uncertain_mut(incoming) = false;
                        message
                    }
                    Err(tungstenite::Error::Io(error))
                        if error.kind() == io::ErrorKind::WouldBlock =>
                    {
                        if self.socket(incoming).get_ref().delivered() != delivered {
                            *self.read_uncertain_mut(incoming) = true;
                        } else if self.socket(incoming).get_ref().can_reclaim() {
                            *self.read_uncertain_mut(incoming) = false;
                        }
                        break;
                    }
                    Err(
                        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed,
                    ) => {
                        observe(incoming, &mut Message::Close(None));
                        *self.closed_mut(incoming) = true;
                        break;
                    }
                    Err(tungstenite::Error::Protocol(
                        tungstenite::error::ProtocolError::ResetWithoutClosingHandshake,
                    )) => {
                        observe(incoming, &mut Message::Close(None));
                        *self.closed_mut(incoming) = true;
                        break;
                    }
                    Err(tungstenite::Error::Io(error)) if disconnected(&error) => {
                        observe(incoming, &mut Message::Close(None));
                        *self.closed_mut(incoming) = true;
                        break;
                    }
                    Err(error) => return Err(error.into()),
                };
                self.mark_reclaim_if_large_message(incoming, &message);
                observe(incoming, &mut message);
                if matches!(message, Message::Ping(_) | Message::Pong(_)) {
                    let needs_flush = flush(self.socket_mut(incoming))?;
                    *self.pending_mut(incoming) = needs_flush;
                    self.reclaim(incoming);
                    continue;
                }
                let destination = !incoming;
                if self.closed(destination) {
                    continue;
                }
                self.mark_reclaim_if_large_message(destination, &message);
                let closing = matches!(message, Message::Close(_));
                match self.socket_mut(destination).send(message) {
                    Ok(()) => {}
                    Err(tungstenite::Error::Io(error))
                        if error.kind() == io::ErrorKind::WouldBlock =>
                    {
                        *self.pending_mut(destination) = true
                    }
                    Err(
                        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed,
                    ) => *self.closed_mut(destination) = true,
                    Err(tungstenite::Error::Io(error)) if disconnected(&error) => {
                        *self.closed_mut(destination) = true
                    }
                    Err(error) => return Err(error.into()),
                }
                if closing {
                    // read() queued the close reply; the sender may already have exited.
                    let _ = flush(self.socket_mut(incoming));
                    *self.closed_mut(incoming) = true;
                    break;
                }
                self.reclaim(incoming);
                self.reclaim(destination);
            }
        }
        self.reclaim(false);
        self.reclaim(true);
        self.trim_released_storage();
        Ok(())
    }

    fn socket(&self, incoming: bool) -> &Socket {
        if incoming {
            self.upstream.get()
        } else {
            self.downstream.get()
        }
    }

    fn socket_mut(&mut self, incoming: bool) -> &mut Socket {
        if incoming {
            self.upstream.get_mut()
        } else {
            self.downstream.get_mut()
        }
    }

    fn pending_mut(&mut self, incoming: bool) -> &mut bool {
        if incoming {
            &mut self.upstream_pending
        } else {
            &mut self.downstream_pending
        }
    }
    fn pending(&self, incoming: bool) -> bool {
        if incoming {
            self.upstream_pending
        } else {
            self.downstream_pending
        }
    }
    fn read_uncertain(&self, incoming: bool) -> bool {
        if incoming {
            self.upstream_read_uncertain
        } else {
            self.downstream_read_uncertain
        }
    }

    fn read_uncertain_mut(&mut self, incoming: bool) -> &mut bool {
        if incoming {
            &mut self.upstream_read_uncertain
        } else {
            &mut self.downstream_read_uncertain
        }
    }

    fn closed(&self, incoming: bool) -> bool {
        if incoming {
            self.upstream_closed
        } else {
            self.downstream_closed
        }
    }

    fn closed_mut(&mut self, incoming: bool) -> &mut bool {
        if incoming {
            &mut self.upstream_closed
        } else {
            &mut self.downstream_closed
        }
    }

    fn mark_reclaim(&mut self, incoming: bool) {
        if incoming {
            self.upstream.mark_reclaim();
        } else {
            self.downstream.mark_reclaim();
        }
    }

    fn mark_reclaim_if_large_frame(&mut self, incoming: bool) {
        if self.socket(incoming).get_ref().large_frame_seen() {
            self.mark_reclaim(incoming);
        }
    }

    fn mark_reclaim_if_large_message(&mut self, incoming: bool, message: &Message) {
        if message.len() >= RECLAIM_THRESHOLD {
            self.mark_reclaim(incoming);
        }
    }

    fn fragmented(&self, incoming: bool) -> bool {
        self.socket(incoming).get_ref().fragmented()
    }

    // Rebuilding the WebSocket resets its parser; only do so when this socket
    // cannot still own unread frame, fragment, or control state.
    fn reclaim(&mut self, incoming: bool) {
        if !self.needs_reclaim(incoming)
            || self.closed(incoming)
            || self.pending(incoming)
            || self.fragmented(incoming)
            || self.read_uncertain(incoming)
            || !self.socket(incoming).can_read()
            || !self.socket(incoming).can_write()
            || !self.socket(incoming).get_ref().can_reclaim()
        {
            return;
        }
        let reclaimed = if incoming {
            self.upstream.reclaim()
        } else {
            self.downstream.reclaim()
        };
        self.trim_pending |= reclaimed;
    }

    fn needs_reclaim(&self, incoming: bool) -> bool {
        if incoming {
            self.upstream.needs_reclaim()
        } else {
            self.downstream.needs_reclaim()
        }
    }

    fn trim_released_storage(&mut self) {
        if !self.trim_pending
            || self.downstream_pending
            || self.upstream_pending
            || self.downstream.needs_reclaim()
            || self.upstream.needs_reclaim()
        {
            return;
        }
        self.trim_pending = false;
        #[cfg(target_os = "linux")]
        unsafe {
            // The allocator may retain arenas after dropping an exceptional frame.
            libc::malloc_trim(0);
        }
    }
}

fn flush(socket: &mut Socket) -> Result<bool> {
    match socket.flush() {
        Ok(()) => Ok(false),
        Err(tungstenite::Error::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => Ok(true),
        Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => Ok(false),
        Err(tungstenite::Error::Io(error)) if disconnected(&error) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn disconnected(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset | io::ErrorKind::UnexpectedEof
    )
}
