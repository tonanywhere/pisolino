mod stream;

use crate::transport::*;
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
    assert!(endpoint.accept().unwrap().is_none());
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
    let downstream = endpoint.accept().unwrap().unwrap();
    let start = Instant::now();
    let result = bridge(
        downstream,
        &upstream_path,
        Duration::from_millis(50),
        Duration::from_millis(50),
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
    let downstream = endpoint.accept().unwrap().expect("a queued connection");
    bridge(
        downstream,
        upstream,
        Duration::from_secs(2),
        Duration::from_secs(2),
    )
    .unwrap()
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
