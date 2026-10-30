use std::collections::VecDeque;
use std::io::{self, Cursor, Read, Write};
use tungstenite::{protocol::Role, Error, Message, WebSocket};

use crate::transport::stream::*;

struct OneByte(Cursor<Vec<u8>>);

impl Read for OneByte {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let length = buffer.len().min(1);
        self.0.read(&mut buffer[..length])
    }
}

enum ReadStep {
    Bytes(Vec<u8>),
    WouldBlock,
}

struct Scripted {
    steps: VecDeque<ReadStep>,
}

impl Scripted {
    fn new(steps: impl IntoIterator<Item = ReadStep>) -> Self {
        Self {
            steps: steps.into_iter().collect(),
        }
    }
}

impl Read for Scripted {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let Some(step) = self.steps.front_mut() else {
            return Ok(0);
        };
        match step {
            ReadStep::WouldBlock => {
                self.steps.pop_front();
                Err(io::Error::from(io::ErrorKind::WouldBlock))
            }
            ReadStep::Bytes(bytes) => {
                let length = buffer.len().min(bytes.len());
                buffer[..length].copy_from_slice(&bytes[..length]);
                if length == bytes.len() {
                    self.steps.pop_front();
                } else {
                    bytes.drain(..length);
                }
                Ok(length)
            }
        }
    }
}

impl Write for Scripted {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn masked_text_frame(payload: &[u8]) -> Vec<u8> {
    let mask = [1, 2, 3, 4];
    let mut frame = Vec::with_capacity(payload.len() + 14);
    frame.push(0x81);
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

fn read_message(socket: &mut WebSocket<BoundedStream<Scripted>>) -> Message {
    loop {
        match socket.read() {
            Err(Error::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => continue,
            result => return result.unwrap(),
        }
    }
}

#[test]
fn consumer_waits_for_frame_after_would_block_on_first_header_byte() {
    let raw = masked_text_frame(b"test");
    let next = masked_text_frame(b"next");
    let mut tail = raw[1..].to_vec();
    tail.extend_from_slice(&next);
    let source = Scripted::new([
        ReadStep::Bytes(raw[..1].to_vec()),
        ReadStep::WouldBlock,
        ReadStep::Bytes(tail),
    ]);
    let mut stream = BoundedStream::new(source);
    stream.begin_frames();
    let mut socket = WebSocket::from_raw_socket(stream, Role::Server, None);

    assert_eq!(read_message(&mut socket).to_text().unwrap(), "test");
    assert_eq!(read_message(&mut socket).to_text().unwrap(), "next");
}

#[test]
fn consumer_waits_for_split_extended_mask_header() {
    let payload = vec![b'x'; 126];
    let raw = masked_text_frame(&payload);
    let next = masked_text_frame(b"next");
    let mut tail = raw[8..].to_vec();
    tail.extend_from_slice(&next);
    let source = Scripted::new([
        ReadStep::Bytes(raw[..3].to_vec()),
        ReadStep::WouldBlock,
        ReadStep::Bytes(raw[3..8].to_vec()),
        ReadStep::WouldBlock,
        ReadStep::Bytes(tail),
    ]);
    let mut stream = BoundedStream::new(source);
    stream.begin_frames();
    let mut socket = WebSocket::from_raw_socket(stream, Role::Server, None);

    assert_eq!(
        read_message(&mut socket).to_text().unwrap().as_bytes(),
        payload.as_slice()
    );
    assert_eq!(read_message(&mut socket).to_text().unwrap(), "next");
}

#[test]
fn preserves_coalesced_masked_and_extended_frames() {
    let mut raw = vec![0x81, 0x05];
    raw.extend_from_slice(b"hello");
    raw.extend_from_slice(&[0x89, 0x83, 1, 2, 3, 4, 104, 103, 100]);
    raw.extend_from_slice(&[0x82, 126, 0, 3, b'a', b'b', b'c']);

    let mut stream = BoundedStream::new(Cursor::new(raw.clone()));
    stream.begin_frames();
    let mut received = Vec::new();
    while received.len() < raw.len() {
        let mut buffer = [0; 64];
        let size = stream.read(&mut buffer).unwrap();
        assert!(size > 0);
        received.extend_from_slice(&buffer[..size]);
    }
    assert_eq!(received, raw);
}

#[test]
fn retains_partial_header_and_payload() {
    let raw = vec![0x81, 126, 0, 4, b't', b'e', b's', b't'];
    let mut stream = BoundedStream::new(OneByte(Cursor::new(raw.clone())));
    stream.begin_frames();
    let mut received = Vec::new();
    while received.len() < raw.len() {
        let mut buffer = [0; 64];
        let size = stream.read(&mut buffer).unwrap();
        assert!(size > 0);
        received.extend_from_slice(&buffer[..size]);
    }
    assert_eq!(received, raw);
}
