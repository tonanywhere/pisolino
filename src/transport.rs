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
    time::Duration,
};
use tempfile::TempDir;
use tungstenite::{protocol::WebSocketConfig, Message, WebSocket};

// Codex startup catalogs can exceed 13 MiB; retain the protocol's 64 MiB cap.
const BUFFER_LIMIT: usize = 64 * 1024 * 1024;

pub struct Endpoint {
    _directory: TempDir,
    pub path: PathBuf,
    pub listener: UnixListener,
}

impl Endpoint {
    pub fn new() -> Result<Self> {
        let directory = tempfile::Builder::new().prefix("agent-idle-").tempdir()?;
        let path = directory.path().join("rpc.sock");
        let listener = UnixListener::bind(&path)?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            _directory: directory,
            path,
            listener,
        })
    }
    pub fn accept(&self, upstream: &Path) -> Result<Option<Proxy>> {
        let downstream = match self.listener.accept() {
            Ok((stream, _)) => stream,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                return Ok(None)
            }
            Err(error) => return Err(error.into()),
        };
        let server = InterruptSafe(retry(|| UnixStream::connect(upstream))?);
        let downstream = InterruptSafe(downstream);
        for stream in [&downstream, &server] {
            stream.set_read_timeout(Some(Duration::from_secs(2)))?;
            stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        }
        let config = WebSocketConfig::default()
            .max_message_size(Some(BUFFER_LIMIT))
            .max_frame_size(Some(BUFFER_LIMIT))
            .write_buffer_size(0)
            .max_write_buffer_size(BUFFER_LIMIT + 65536);
        let (upstream, response) =
            tungstenite::client::client_with_config("ws://localhost/rpc", server, Some(config))?;
        let downstream = tungstenite::accept_hdr_with_config(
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
        Ok(Some(Proxy {
            downstream,
            upstream,
            downstream_closed: false,
            upstream_closed: false,
            downstream_pending: false,
            upstream_pending: false,
        }))
    }
}

pub struct Proxy {
    downstream: WebSocket<InterruptSafe<UnixStream>>,
    upstream: WebSocket<InterruptSafe<UnixStream>>,
    downstream_closed: bool,
    upstream_closed: bool,
    downstream_pending: bool,
    upstream_pending: bool,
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
            self.downstream_pending = flush(&mut self.downstream)?;
        }
        if self.upstream_pending && !self.upstream_closed {
            self.upstream_pending = flush(&mut self.upstream)?;
        }
        for incoming in [false, true] {
            for _ in 0..64 {
                if (incoming && (self.upstream_closed || self.downstream_pending))
                    || (!incoming && (self.downstream_closed || self.upstream_pending))
                {
                    break;
                }
                let socket = if incoming {
                    &mut self.upstream
                } else {
                    &mut self.downstream
                };
                let mut message = match socket.read() {
                    Ok(message) => message,
                    Err(tungstenite::Error::Io(error))
                        if error.kind() == io::ErrorKind::WouldBlock =>
                    {
                        break
                    }
                    Err(
                        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed,
                    ) => {
                        observe(incoming, &mut Message::Close(None));
                        if incoming {
                            self.upstream_closed = true;
                        } else {
                            self.downstream_closed = true;
                        }
                        break;
                    }
                    Err(tungstenite::Error::Protocol(
                        tungstenite::error::ProtocolError::ResetWithoutClosingHandshake,
                    )) => {
                        observe(incoming, &mut Message::Close(None));
                        if incoming {
                            self.upstream_closed = true;
                        } else {
                            self.downstream_closed = true;
                        }
                        break;
                    }
                    Err(tungstenite::Error::Io(error)) if disconnected(&error) => {
                        observe(incoming, &mut Message::Close(None));
                        if incoming {
                            self.upstream_closed = true;
                        } else {
                            self.downstream_closed = true;
                        }
                        break;
                    }
                    Err(error) => return Err(error.into()),
                };
                observe(incoming, &mut message);
                let (destination, pending, closed) = if incoming {
                    (
                        &mut self.downstream,
                        &mut self.downstream_pending,
                        &mut self.downstream_closed,
                    )
                } else {
                    (
                        &mut self.upstream,
                        &mut self.upstream_pending,
                        &mut self.upstream_closed,
                    )
                };
                if matches!(message, Message::Ping(_) | Message::Pong(_)) {
                    // Each WebSocket leg owns its own ping/pong exchange.
                    let source = if incoming {
                        &mut self.upstream
                    } else {
                        &mut self.downstream
                    };
                    let needs_flush = flush(source)?;
                    if incoming {
                        self.upstream_pending |= needs_flush;
                    } else {
                        self.downstream_pending |= needs_flush;
                    }
                    continue;
                }
                if *closed {
                    continue;
                }
                let closing = matches!(message, Message::Close(_));
                match destination.send(message) {
                    Ok(()) => {}
                    Err(tungstenite::Error::Io(error))
                        if error.kind() == io::ErrorKind::WouldBlock =>
                    {
                        *pending = true
                    }
                    Err(
                        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed,
                    ) => *closed = true,
                    Err(tungstenite::Error::Io(error)) if disconnected(&error) => *closed = true,
                    Err(error) => return Err(error.into()),
                }
                if closing {
                    // read() queued the close reply; the sender may already have exited.
                    if incoming {
                        let _ = self.upstream.flush();
                        self.upstream_closed = true;
                    } else {
                        let _ = self.downstream.flush();
                        self.downstream_closed = true;
                    }
                    break;
                }
            }
        }
        Ok(())
    }
}

fn flush(socket: &mut WebSocket<InterruptSafe<UnixStream>>) -> Result<bool> {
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
