mod stream;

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

#[allow(clippy::large_enum_variant)]
pub enum Accepted {
    Proxy(Proxy),
    Idle,
    Dropped,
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
    pub fn accept(
        &self,
        upstream: &Path,
        downstream_timeout: Duration,
        upstream_timeout: Duration,
        tolerate_failure: bool,
    ) -> Result<Accepted> {
        let downstream = match self.listener.accept() {
            Ok((stream, _)) => stream,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                return Ok(Accepted::Idle)
            }
            Err(error) => return Err(error.into()),
        };
        // The queued connection is consumed even when the handshake fails, so
        // dropping it cannot leave the listener readable.
        match bridge(downstream, upstream, downstream_timeout, upstream_timeout) {
            Ok(proxy) => Ok(Accepted::Proxy(proxy)),
            Err(error) if tolerate_failure => {
                if std::env::var_os("PISOLINO_DEBUG").is_some() {
                    eprintln!("\r\npisolino debug: dropped Codex connection handshake: {error}");
                }
                Ok(Accepted::Dropped)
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

fn bridge(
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

struct SocketSlot {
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

    fn get_ref(&self) -> &BoundedStream<InterruptSafe<UnixStream>> {
        self.get().get_ref()
    }
}

pub struct Proxy {
    downstream: SocketSlot,
    upstream: SocketSlot,
    downstream_closed: bool,
    upstream_closed: bool,
    downstream_pending: bool,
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

#[cfg(test)]
mod tests {
    use super::{Accepted, Endpoint, Proxy};
    use std::{
        io::Write,
        os::unix::net::{UnixListener, UnixStream},
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };
    use tempfile::tempdir;
    use tungstenite::Message;

    #[test]
    fn accept_reports_idle_without_a_pending_connection() {
        let endpoint = Endpoint::new().unwrap();
        match endpoint
            .accept(
                std::path::Path::new("/nonexistent"),
                Duration::from_millis(50),
                Duration::from_millis(50),
                false,
            )
            .unwrap()
        {
            Accepted::Idle => {}
            _ => panic!("expected idle"),
        }
    }

    #[test]
    fn handshake_times_out_without_a_peer_reply() {
        let directory = tempdir().unwrap();
        let upstream_path = directory.path().join("upstream.sock");
        let listener = UnixListener::bind(&upstream_path).unwrap();
        let server = thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            thread::sleep(Duration::from_millis(500));
        });
        let endpoint = Endpoint::new().unwrap();
        let proxy_path = endpoint.path.clone();
        let (connected_tx, connected_rx) = mpsc::channel();
        let client = thread::spawn(move || {
            let stream = UnixStream::connect(proxy_path).unwrap();
            connected_tx.send(()).unwrap();
            let _ = tungstenite::client("ws://localhost/rpc", stream);
        });
        connected_rx.recv().unwrap();
        let start = Instant::now();
        let result = endpoint.accept(
            &upstream_path,
            Duration::from_millis(50),
            Duration::from_millis(50),
            false,
        );
        let Err(error) = result else {
            panic!("expected a handshake error")
        };
        let message = error.to_string().to_lowercase();
        assert!(
            message.contains("timed out")
                || message.contains("resource temporarily unavailable")
                || message.contains("wouldblock")
                || message.contains("deadline"),
            "{error}"
        );
        assert!(start.elapsed() < Duration::from_secs(1));
        client.join().unwrap();
        server.join().unwrap();
    }

    fn accepted(endpoint: &Endpoint, upstream: &std::path::Path) -> Proxy {
        match endpoint
            .accept(
                upstream,
                Duration::from_secs(2),
                Duration::from_secs(2),
                false,
            )
            .unwrap()
        {
            Accepted::Proxy(proxy) => proxy,
            _ => panic!("expected a proxy"),
        }
    }

    fn frame(fin: bool, opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
        let mut frame = Vec::with_capacity(payload.len() + 14);
        frame.push(if fin { 0x80 } else { 0 } | opcode);
        match payload.len() {
            0..=125 => frame.push(0x80 | payload.len() as u8),
            126..=65535 => {
                frame.push(0x80 | 126);
                frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
            }
            length => {
                frame.push(0x80 | 127);
                frame.extend_from_slice(&(length as u64).to_be_bytes());
            }
        }
        frame.extend_from_slice(&mask);
        frame.extend(
            payload
                .iter()
                .enumerate()
                .map(|(index, byte)| *byte ^ mask[index % 4]),
        );
        frame
    }
    fn unmasked_frame(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
        let mut frame = Vec::with_capacity(payload.len() + 10);
        frame.push(if fin { 0x80 } else { 0 } | opcode);
        match payload.len() {
            0..=125 => frame.push(payload.len() as u8),
            126..=65535 => {
                frame.push(126);
                frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
            }
            length => {
                frame.push(127);
                frame.extend_from_slice(&(length as u64).to_be_bytes());
            }
        }
        frame.extend_from_slice(payload);
        frame
    }

    #[test]
    fn proxy_preserves_coalesced_messages_and_interleaved_ping() {
        let upstream_directory = tempdir().unwrap();
        let upstream_path = upstream_directory.path().join("upstream.sock");
        let upstream_listener = UnixListener::bind(&upstream_path).unwrap();
        let (upstream_ready_tx, upstream_ready_rx) = mpsc::sync_channel(0);
        let (messages_tx, messages_rx) = mpsc::channel();
        let upstream = thread::spawn(move || {
            upstream_ready_tx.send(()).unwrap();
            let (stream, _) = upstream_listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            for _ in 0..3 {
                messages_tx.send(socket.read().unwrap()).unwrap();
            }
        });
        upstream_ready_rx.recv().unwrap();

        let endpoint = Endpoint::new().unwrap();
        let proxy_path = endpoint.path.clone();
        let large = (0..2 * 1024 * 1024)
            .map(|index| b'a' + (index % 26) as u8)
            .collect::<Vec<_>>();
        let expected_large = large.clone();
        let (client_connected_tx, client_connected_rx) = mpsc::sync_channel(0);
        let (client_ready_tx, client_ready_rx) = mpsc::sync_channel(0);
        let (pong_tx, pong_rx) = mpsc::channel();
        let client = thread::spawn(move || {
            let stream = UnixStream::connect(proxy_path).unwrap();
            client_connected_tx.send(()).unwrap();
            let (mut socket, _) = tungstenite::client("ws://localhost/rpc", stream).unwrap();
            client_ready_tx.send(()).unwrap();

            let mut wire = frame(true, 0x1, &large, [1, 2, 3, 4]);
            wire.extend(frame(true, 0x1, b"next", [5, 6, 7, 8]));
            wire.extend(frame(false, 0x1, b"frag", [9, 10, 11, 12]));
            wire.extend(frame(true, 0x9, b"ping", [13, 14, 15, 16]));
            wire.extend(frame(true, 0x0, b"mented", [17, 18, 19, 20]));
            socket.get_mut().write_all(&wire).unwrap();

            loop {
                if let Message::Pong(payload) = socket.read().unwrap() {
                    pong_tx.send(payload).unwrap();
                    break;
                }
            }
        });
        client_connected_rx.recv().unwrap();
        let mut proxy = accepted(&endpoint, &upstream_path);
        client_ready_rx.recv().unwrap();

        let mut messages = Vec::new();
        let mut saw_ping = false;
        let mut pong = None;
        for _ in 0..100_000 {
            proxy
                .pump(|incoming, message| {
                    if !incoming
                        && matches!(message, Message::Ping(payload) if payload.as_ref() == b"ping")
                    {
                        saw_ping = true;
                    }
                })
                .unwrap();
            while let Ok(message) = messages_rx.try_recv() {
                messages.push(message);
            }
            if pong.is_none() {
                pong = pong_rx.try_recv().ok();
            }
            if messages.len() == 3 && pong.is_some() {
                break;
            }
            thread::yield_now();
        }

        client.join().unwrap();
        upstream.join().unwrap();
        assert!(saw_ping);
        assert_eq!(pong.unwrap().as_ref(), b"ping");
        assert_eq!(messages.len(), 3);
        assert_eq!(
            messages[0].to_text().unwrap().as_bytes(),
            expected_large.as_slice()
        );
        assert_eq!(messages[1].to_text().unwrap(), "next");
        assert_eq!(messages[2].to_text().unwrap(), "fragmented");
    }

    #[test]
    fn proxy_drains_opposite_large_message_after_standalone_ping() {
        let upstream_directory = tempdir().unwrap();
        let upstream_path = upstream_directory.path().join("upstream.sock");
        let upstream_listener = UnixListener::bind(&upstream_path).unwrap();
        let (upstream_ready_tx, upstream_ready_rx) = mpsc::sync_channel(0);
        let (send_large_tx, send_large_rx) = mpsc::sync_channel(0);
        let large = (0..2 * 1024 * 1024)
            .map(|index| b'a' + (index % 26) as u8)
            .collect::<Vec<_>>();
        let expected_large = large.clone();
        let upstream = thread::spawn(move || {
            upstream_ready_tx.send(()).unwrap();
            let (stream, _) = upstream_listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            send_large_rx.recv().unwrap();
            socket
                .send(Message::Text(String::from_utf8(large).unwrap().into()))
                .unwrap();
        });
        upstream_ready_rx.recv().unwrap();

        let endpoint = Endpoint::new().unwrap();
        let proxy_path = endpoint.path.clone();
        let (client_connected_tx, client_connected_rx) = mpsc::sync_channel(0);
        let (client_ready_tx, client_ready_rx) = mpsc::sync_channel(0);
        let (pong_tx, pong_rx) = mpsc::channel();
        let (message_tx, message_rx) = mpsc::channel();
        let client = thread::spawn(move || {
            let stream = UnixStream::connect(proxy_path).unwrap();
            client_connected_tx.send(()).unwrap();
            let (mut socket, _) = tungstenite::client("ws://localhost/rpc", stream).unwrap();
            client_ready_tx.send(()).unwrap();
            socket.send(Message::Ping(b"ping".to_vec().into())).unwrap();

            let mut got_pong = false;
            let mut got_message = false;
            while !got_pong || !got_message {
                match socket.read().unwrap() {
                    Message::Pong(payload) => {
                        pong_tx.send(payload).unwrap();
                        got_pong = true;
                    }
                    message @ Message::Text(_) => {
                        message_tx.send(message).unwrap();
                        got_message = true;
                    }
                    _ => {}
                }
            }
        });
        client_connected_rx.recv().unwrap();
        let mut proxy = accepted(&endpoint, &upstream_path);
        client_ready_rx.recv().unwrap();

        let mut ping_seen = false;
        let mut send_large = Some(send_large_tx);
        let mut pong = None;
        let mut message = None;
        for _ in 0..100_000 {
            proxy
                .pump(|incoming, incoming_message| {
                    if !incoming
                        && matches!(
                            incoming_message,
                            Message::Ping(payload) if payload.as_ref() == b"ping"
                        )
                    {
                        ping_seen = true;
                        if let Some(sender) = send_large.take() {
                            sender.send(()).unwrap();
                        }
                    }
                })
                .unwrap();
            if pong.is_none() {
                pong = pong_rx.try_recv().ok();
            }
            if message.is_none() {
                message = message_rx.try_recv().ok();
            }
            if pong.is_some() && message.is_some() && !proxy.downstream_pending {
                break;
            }
            thread::yield_now();
        }

        client.join().unwrap();
        upstream.join().unwrap();
        assert!(ping_seen);
        assert!(!proxy.downstream_pending);
        assert_eq!(pong.unwrap().as_ref(), b"ping");
        assert_eq!(
            message.unwrap().to_text().unwrap().as_bytes(),
            expected_large.as_slice()
        );
        assert!(!proxy.downstream.get_ref().fragmented());
    }
    #[test]
    fn proxy_reclaims_large_write_before_next_small_message() {
        let upstream_directory = tempdir().unwrap();
        let upstream_path = upstream_directory.path().join("upstream.sock");
        let upstream_listener = UnixListener::bind(&upstream_path).unwrap();
        let (upstream_ready_tx, upstream_ready_rx) = mpsc::sync_channel(0);
        let (send_large_tx, send_large_rx) = mpsc::sync_channel(0);
        let large = (0..2 * 1024 * 1024)
            .map(|index| b'a' + (index % 26) as u8)
            .collect::<Vec<_>>();
        let expected_large = large.clone();
        let upstream = thread::spawn(move || {
            upstream_ready_tx.send(()).unwrap();
            let (stream, _) = upstream_listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            send_large_rx.recv().unwrap();
            socket
                .send(Message::Text(String::from_utf8(large).unwrap().into()))
                .unwrap();
            socket.send(Message::Text("next".into())).unwrap();
        });
        upstream_ready_rx.recv().unwrap();

        let endpoint = Endpoint::new().unwrap();
        let proxy_path = endpoint.path.clone();
        let (client_connected_tx, client_connected_rx) = mpsc::sync_channel(0);
        let (client_ready_tx, client_ready_rx) = mpsc::sync_channel(0);
        let (start_read_tx, start_read_rx) = mpsc::sync_channel(0);
        let (messages_tx, messages_rx) = mpsc::channel();
        let client = thread::spawn(move || {
            let stream = UnixStream::connect(proxy_path).unwrap();
            client_connected_tx.send(()).unwrap();
            let (mut socket, _) = tungstenite::client("ws://localhost/rpc", stream).unwrap();
            client_ready_tx.send(()).unwrap();
            socket.send(Message::Ping(Vec::new().into())).unwrap();
            start_read_rx.recv().unwrap();

            let mut messages = Vec::new();
            while messages.len() < 2 {
                if let Message::Text(message) = socket.read().unwrap() {
                    messages.push(message);
                }
            }
            messages_tx.send(messages).unwrap();
        });
        client_connected_rx.recv().unwrap();
        let mut proxy = accepted(&endpoint, &upstream_path);
        client_ready_rx.recv().unwrap();

        let mut send_large = Some(send_large_tx);
        let mut start_read = Some(start_read_tx);
        let mut saw_pending = false;
        let mut messages = None;
        for _ in 0..100_000 {
            proxy
                .pump(|incoming, message| {
                    if !incoming && matches!(message, Message::Ping(_)) {
                        if let Some(sender) = send_large.take() {
                            sender.send(()).unwrap();
                        }
                    }
                })
                .unwrap();
            if proxy.downstream_pending {
                saw_pending = true;
                if let Some(sender) = start_read.take() {
                    sender.send(()).unwrap();
                }
            }
            if messages.is_none() {
                messages = messages_rx.try_recv().ok();
            }
            if messages.is_some() && !proxy.downstream_pending {
                break;
            }
            thread::yield_now();
        }

        client.join().unwrap();
        upstream.join().unwrap();
        let messages = messages.unwrap();
        assert!(saw_pending);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].as_bytes(), expected_large.as_slice());
        assert_eq!(messages[1], "next");
    }
    #[test]
    fn proxy_reclaims_fragmented_large_write_after_control_and_small_request() {
        let upstream_directory = tempdir().unwrap();
        let upstream_path = upstream_directory.path().join("upstream.sock");
        let upstream_listener = UnixListener::bind(&upstream_path).unwrap();
        let (upstream_ready_tx, upstream_ready_rx) = mpsc::sync_channel(0);
        let large = (0..2 * 1024 * 1024)
            .map(|index| b'a' + (index % 26) as u8)
            .collect::<Vec<_>>();
        let expected_large = large.clone();
        let upstream = thread::spawn(move || {
            upstream_ready_tx.send(()).unwrap();
            let (stream, _) = upstream_listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            loop {
                if socket.read().unwrap() == Message::Text("small".into()) {
                    break;
                }
            }
            let mut wire = Vec::new();
            for (index, chunk) in large.chunks(64 * 1024).enumerate() {
                let final_frame = (index + 1) * 64 * 1024 >= large.len();
                wire.extend(unmasked_frame(
                    final_frame,
                    if index == 0 { 1 } else { 0 },
                    chunk,
                ));
                if index == 0 {
                    wire.extend(unmasked_frame(true, 9, b"upstream-ping"));
                }
            }
            wire.extend(unmasked_frame(true, 1, b"next"));
            socket.get_mut().write_all(&wire).unwrap();
        });
        upstream_ready_rx.recv().unwrap();

        let endpoint = Endpoint::new().unwrap();
        let proxy_path = endpoint.path.clone();
        let (client_connected_tx, client_connected_rx) = mpsc::sync_channel(0);
        let (client_ready_tx, client_ready_rx) = mpsc::sync_channel(0);
        let (start_read_tx, start_read_rx) = mpsc::sync_channel(0);
        let (messages_tx, messages_rx) = mpsc::channel();
        let client = thread::spawn(move || {
            let stream = UnixStream::connect(proxy_path).unwrap();
            client_connected_tx.send(()).unwrap();
            let (mut socket, _) = tungstenite::client("ws://localhost/rpc", stream).unwrap();
            client_ready_tx.send(()).unwrap();
            socket
                .send(Message::Ping(b"downstream-ping".to_vec().into()))
                .unwrap();
            socket.send(Message::Text("small".into())).unwrap();
            start_read_rx.recv().unwrap();

            let mut messages = Vec::new();
            let mut saw_pong = false;
            while messages.len() < 2 || !saw_pong {
                match socket.read().unwrap() {
                    Message::Pong(payload) if payload.as_ref() == b"downstream-ping" => {
                        saw_pong = true;
                    }
                    Message::Text(message) => messages.push(message),
                    _ => {}
                }
            }
            messages_tx.send((messages, saw_pong)).unwrap();
        });
        client_connected_rx.recv().unwrap();
        let mut proxy = accepted(&endpoint, &upstream_path);
        client_ready_rx.recv().unwrap();

        let mut saw_pending = false;
        let mut saw_downstream_ping = false;
        let mut saw_upstream_ping = false;
        let mut messages = None;
        let mut start_read = Some(start_read_tx);
        for _ in 0..100_000 {
            proxy
                .pump(|incoming, message| {
                    if !incoming
                        && matches!(message, Message::Ping(payload)
                            if payload.as_ref() == b"downstream-ping")
                    {
                        saw_downstream_ping = true;
                    }
                    if incoming
                        && matches!(message, Message::Ping(payload)
                            if payload.as_ref() == b"upstream-ping")
                    {
                        saw_upstream_ping = true;
                    }
                })
                .unwrap();
            if proxy.downstream_pending {
                saw_pending = true;
                if let Some(sender) = start_read.take() {
                    sender.send(()).unwrap();
                }
            }
            if messages.is_none() {
                messages = messages_rx.try_recv().ok();
            }
            if messages.is_some() && !proxy.downstream_pending {
                break;
            }
            thread::yield_now();
        }

        client.join().unwrap();
        upstream.join().unwrap();
        let (messages, saw_pong) = messages.unwrap();
        assert!(saw_pending);
        assert!(saw_downstream_ping);
        assert!(saw_upstream_ping);
        assert!(saw_pong);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].as_bytes(), expected_large.as_slice());
        assert_eq!(messages[1], "next");
        assert!(!proxy.upstream.get_ref().large_frame_seen());
        assert!(!proxy.downstream.get_ref().large_frame_seen());
    }

    #[test]
    fn proxy_closes_both_directions_without_post_close_forwarding() {
        for client_initiated in [true, false] {
            let upstream_directory = tempdir().unwrap();
            let upstream_path = upstream_directory.path().join("upstream.sock");
            let upstream_listener = UnixListener::bind(&upstream_path).unwrap();
            let (upstream_ready_tx, upstream_ready_rx) = mpsc::sync_channel(0);
            let (upstream_close_tx, upstream_close_rx) = mpsc::channel();
            let upstream = thread::spawn(move || {
                upstream_ready_tx.send(()).unwrap();
                let (stream, _) = upstream_listener.accept().unwrap();
                let mut socket = tungstenite::accept(stream).unwrap();
                socket
                    .get_mut()
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                if !client_initiated {
                    socket.send(Message::Close(None)).unwrap();
                    socket
                        .get_mut()
                        .write_all(&[0x81, 4, b'l', b'a', b't', b'e'])
                        .unwrap();
                }
                loop {
                    match socket.read().unwrap() {
                        Message::Close(_) => {
                            upstream_close_tx.send(()).unwrap();
                            break;
                        }
                        Message::Text(_) | Message::Binary(_) => {
                            panic!("application data crossed a close exchange")
                        }
                        _ => {}
                    }
                }
            });
            upstream_ready_rx.recv().unwrap();

            let endpoint = Endpoint::new().unwrap();
            let proxy_path = endpoint.path.clone();
            let (client_connected_tx, client_connected_rx) = mpsc::sync_channel(0);
            let (client_ready_tx, client_ready_rx) = mpsc::sync_channel(0);
            let (client_close_tx, client_close_rx) = mpsc::channel();
            let client = thread::spawn(move || {
                let stream = UnixStream::connect(proxy_path).unwrap();
                client_connected_tx.send(()).unwrap();
                let (mut socket, _) = tungstenite::client("ws://localhost/rpc", stream).unwrap();
                socket
                    .get_mut()
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                client_ready_tx.send(()).unwrap();
                if client_initiated {
                    socket.send(Message::Close(None)).unwrap();
                    socket
                        .get_mut()
                        .write_all(&frame(true, 0x1, b"late", [1, 2, 3, 4]))
                        .unwrap();
                }
                loop {
                    match socket.read().unwrap() {
                        Message::Close(_) => {
                            socket.flush().unwrap();
                            client_close_tx.send(()).unwrap();
                            break;
                        }
                        Message::Text(_) | Message::Binary(_) => {
                            panic!("application data crossed a close exchange")
                        }
                        _ => {}
                    }
                }
            });
            client_connected_rx.recv().unwrap();
            let mut proxy = accepted(&endpoint, &upstream_path);
            client_ready_rx.recv().unwrap();

            let mut forwarded_application = 0;
            let mut upstream_close_seen = false;
            let mut client_close_seen = false;
            for _ in 0..100_000 {
                proxy
                    .pump(|_, message| {
                        if matches!(message, Message::Text(_) | Message::Binary(_)) {
                            forwarded_application += 1;
                        }
                    })
                    .unwrap();
                upstream_close_seen |= upstream_close_rx.try_recv().is_ok();
                client_close_seen |= client_close_rx.try_recv().is_ok();
                if proxy.disconnected() && upstream_close_seen && client_close_seen {
                    break;
                }
                thread::yield_now();
            }

            assert!(proxy.disconnected());
            assert!(upstream_close_seen);
            assert!(client_close_seen);
            assert_eq!(forwarded_application, 0);
            client.join().unwrap();
            upstream.join().unwrap();
        }
    }
}
