use std::{
    io::{self, Read, Write},
    ops::{Deref, DerefMut},
    os::{
        fd::{AsRawFd, RawFd},
        unix::net::UnixStream,
    },
};

use crate::eintr::{retry_eintr, EintrRetry};

const MAX_FRAME_HEADER: usize = 14;
const HTTP_TERMINATOR: &[u8; 4] = b"\r\n\r\n";

type PeekFn<S> = fn(&S, &mut [u8]) -> io::Result<usize>;

pub(crate) fn peek_unix_stream(
    stream: &EintrRetry<UnixStream>,
    buffer: &mut [u8],
) -> io::Result<usize> {
    retry_eintr(|| {
        let read = unsafe {
            libc::recv(
                stream.0.as_raw_fd(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                libc::MSG_PEEK,
            )
        };
        if read < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(read as usize)
        }
    })
}

#[derive(Clone, Copy)]
enum ReadMode {
    Handshake,
    Frames,
}

/// Bounds each socket read to the current WebSocket frame.
///
/// Handshakes use a native peek on Unix sockets to consume exactly through
/// the HTTP terminator. Once framing starts, only the frame header and its
/// exact payload length are read, so a reset cannot discard the next frame.
pub(crate) struct BoundedStream<S> {
    inner: S,
    mode: ReadMode,
    peek: Option<PeekFn<S>>,
    handshake_tail: [u8; 3],
    handshake_tail_len: usize,
    handshake_finished: bool,
    header: [u8; MAX_FRAME_HEADER],
    header_len: usize,
    header_sent: usize,
    header_target: usize,
    payload_remaining: u64,
    fragmented: bool,
    fragment_size: usize,
    large_frame_seen: bool,
    delivered: usize,
}

impl<S> BoundedStream<S> {
    pub(crate) fn new(inner: S) -> Self {
        Self {
            inner,
            mode: ReadMode::Handshake,
            peek: None,
            handshake_tail: [0; 3],
            handshake_tail_len: 0,
            handshake_finished: false,
            header: [0; MAX_FRAME_HEADER],
            header_len: 0,
            header_sent: 0,
            header_target: 0,
            payload_remaining: 0,
            fragmented: false,
            fragment_size: 0,
            large_frame_seen: false,
            delivered: 0,
        }
    }

    pub(crate) fn new_with_peek(inner: S, peek: PeekFn<S>) -> Self {
        let mut stream = Self::new(inner);
        stream.peek = Some(peek);
        stream
    }

    pub(crate) fn begin_frames(&mut self) {
        self.mode = ReadMode::Frames;
    }

    pub(crate) fn can_reclaim(&self) -> bool {
        matches!(self.mode, ReadMode::Frames)
            && self.header_sent == self.header_len
            && self.payload_remaining == 0
            && !self.fragmented
    }

    pub(crate) fn fragmented(&self) -> bool {
        self.fragmented
    }

    pub(crate) fn large_frame_seen(&self) -> bool {
        self.large_frame_seen
    }

    pub(crate) fn clear_large_frame_seen(&mut self) {
        self.large_frame_seen = false;
    }

    pub(crate) fn delivered(&self) -> usize {
        self.delivered
    }

    fn remember_handshake(&mut self, bytes: &[u8]) {
        if bytes.len() >= self.handshake_tail.len() {
            let tail_len = self.handshake_tail.len();
            self.handshake_tail
                .copy_from_slice(&bytes[bytes.len() - tail_len..]);
            self.handshake_tail_len = self.handshake_tail.len();
            return;
        }
        let keep = (self.handshake_tail.len() - bytes.len()).min(self.handshake_tail_len);
        let start = self.handshake_tail_len - keep;
        self.handshake_tail
            .copy_within(start..self.handshake_tail_len, 0);
        self.handshake_tail[keep..keep + bytes.len()].copy_from_slice(bytes);
        self.handshake_tail_len = keep + bytes.len();
    }

    fn read_handshake(&mut self, buffer: &mut [u8]) -> io::Result<usize>
    where
        S: Read,
    {
        if self.handshake_finished {
            return Ok(0);
        }
        let Some(peek) = self.peek else {
            let read = self.inner.read(&mut buffer[..1])?;
            self.delivered += read;
            return Ok(read);
        };
        let peeked = peek(&self.inner, buffer)?;
        if peeked == 0 {
            return Ok(0);
        }
        let prefix_len = self.handshake_tail_len;
        let terminator_end = (4..=prefix_len + peeked).find(|&end| {
            (0..4).all(|index| {
                let offset = end - 4 + index;
                let byte = if offset < prefix_len {
                    self.handshake_tail[offset]
                } else {
                    buffer[offset - prefix_len]
                };
                byte == HTTP_TERMINATOR[index]
            })
        });
        let to_consume = terminator_end
            .map(|end| end.saturating_sub(prefix_len))
            .unwrap_or(peeked);
        if to_consume == 0 {
            self.handshake_finished = true;
            return Ok(0);
        }
        let read = self.inner.read(&mut buffer[..to_consume])?;
        if read == 0 {
            return Ok(0);
        }
        self.remember_handshake(&buffer[..read]);
        self.delivered += read;
        if terminator_end.is_some_and(|end| read == end.saturating_sub(prefix_len)) {
            self.handshake_finished = true;
        }
        Ok(read)
    }

    fn read_header(&mut self) -> io::Result<usize>
    where
        S: Read,
    {
        if self.header_target == 0 {
            self.header_target = 2;
        }
        while self.header_len < self.header_target {
            let read = self
                .inner
                .read(&mut self.header[self.header_len..self.header_target])?;
            if read == 0 {
                return Ok(0);
            }
            self.header_len += read;
            if self.header_len == 2 {
                let length = self.header[1] & 0x7f;
                self.header_target = match length {
                    126 => 4,
                    127 => 10,
                    _ => 2,
                };
                if self.header[1] & 0x80 != 0 {
                    self.header_target += 4;
                }
            }
        }
        let length = self.header[1] & 0x7f;
        self.payload_remaining = match length {
            126 => u16::from_be_bytes([self.header[2], self.header[3]]) as u64,
            127 => u64::from_be_bytes([
                self.header[2],
                self.header[3],
                self.header[4],
                self.header[5],
                self.header[6],
                self.header[7],
                self.header[8],
                self.header[9],
            ]),
            _ => length as u64,
        };
        let final_frame = self.header[0] & 0x80 != 0;
        let opcode = self.header[0] & 0x0f;
        let payload_size = self.payload_remaining as usize;
        if self.payload_remaining >= super::RECLAIM_THRESHOLD as u64 {
            self.large_frame_seen = true;
        }
        if opcode == 0 {
            self.fragment_size = self.fragment_size.saturating_add(payload_size);
        } else if matches!(opcode, 1 | 2) {
            self.fragment_size = if final_frame { 0 } else { payload_size };
        }
        if self.fragment_size >= super::RECLAIM_THRESHOLD {
            self.large_frame_seen = true;
        }
        if opcode == 0 && final_frame {
            self.fragment_size = 0;
        }
        if matches!(opcode, 0..=2) {
            self.fragmented = !final_frame;
        }
        self.header_sent = 0;
        self.header_target = 0;
        Ok(1)
    }
}

impl<S: Read> Read for BoundedStream<S> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        if matches!(self.mode, ReadMode::Handshake) {
            return self.read_handshake(buffer);
        }
        loop {
            if self.payload_remaining == 0
                && (self.header_len == 0 || self.header_target != 0)
                && self.read_header()? == 0
            {
                return Ok(0);
            }
            if self.header_sent < self.header_len {
                let read = (self.header_len - self.header_sent).min(buffer.len());
                buffer[..read]
                    .copy_from_slice(&self.header[self.header_sent..self.header_sent + read]);
                self.header_sent += read;
                self.delivered += read;
                return Ok(read);
            }
            if self.payload_remaining == 0 {
                self.header_len = 0;
                self.header_sent = 0;
                self.header_target = 0;
                continue;
            }
            let limit = self.payload_remaining.min(buffer.len() as u64) as usize;
            let read = self.inner.read(&mut buffer[..limit])?;
            self.payload_remaining -= read as u64;
            self.delivered += read;
            return Ok(read);
        }
    }
}
impl<S: Write> Write for BoundedStream<S> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.inner.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl<S> Deref for BoundedStream<S> {
    type Target = S;

    fn deref(&self) -> &S {
        &self.inner
    }
}

impl<S> DerefMut for BoundedStream<S> {
    fn deref_mut(&mut self) -> &mut S {
        &mut self.inner
    }
}

impl<S: AsRawFd> AsRawFd for BoundedStream<S> {
    fn as_raw_fd(&self) -> RawFd {
        self.inner.as_raw_fd()
    }
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;
