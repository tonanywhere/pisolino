"""Small WebSocket fixture; no third-party Python packages are required."""
import base64
import hashlib
import json
import os
import socket
import struct


def exact(stream, length):
    data = bytearray()
    while len(data) < length:
        chunk = stream.recv(length - len(data))
        if not chunk:
            raise EOFError
        data.extend(chunk)
    return bytes(data)


def headers(stream):
    data = bytearray()
    while not data.endswith(b'\r\n\r\n'):
        data.extend(exact(stream, 1))
        if len(data) > 16384:
            raise ValueError('handshake too large')
    return data.decode()


def accept(stream):
    request = headers(stream)
    key = next(line.split(':', 1)[1].strip() for line in request.split('\r\n')
               if line.lower().startswith('sec-websocket-key:'))
    digest = base64.b64encode(hashlib.sha1((key + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').encode()).digest()).decode()
    stream.sendall(('HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n'
                    'Connection: Upgrade\r\nSec-WebSocket-Accept: ' + digest + '\r\n\r\n').encode())


def connect(path):
    stream = socket.socket(socket.AF_UNIX)
    stream.connect(path)
    key = base64.b64encode(os.urandom(16)).decode()
    stream.sendall(('GET /rpc HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\n'
                    'Connection: Upgrade\r\nSec-WebSocket-Version: 13\r\n'
                    'Sec-WebSocket-Key: ' + key + '\r\n\r\n').encode())
    assert '101 Switching' in headers(stream)
    return stream


def send(stream, payload, masked=False, opcode=1):
    if not isinstance(payload, bytes):
        payload = json.dumps(payload).encode()
    n = len(payload)
    bit = 128 if masked else 0
    if n < 126:
        prefix = bytes([128 | opcode, bit | n])
    elif n < 65536:
        prefix = bytes([128 | opcode, bit | 126]) + struct.pack('!H', n)
    else:
        prefix = bytes([128 | opcode, bit | 127]) + struct.pack('!Q', n)
    if masked:
        mask = os.urandom(4)
        prefix += mask
        payload = bytes(byte ^ mask[i % 4] for i, byte in enumerate(payload))
    stream.sendall(prefix + payload)


def receive(stream):
    first, second = exact(stream, 2)
    n = second & 127
    if n == 126:
        n = struct.unpack('!H', exact(stream, 2))[0]
    elif n == 127:
        n = struct.unpack('!Q', exact(stream, 8))[0]
    if n > 4 * 1024 * 1024:
        raise ValueError('fixture frame too large')
    mask = exact(stream, 4) if second & 128 else None
    payload = exact(stream, n)
    if mask:
        payload = bytes(byte ^ mask[i % 4] for i, byte in enumerate(payload))
    return first & 15, payload
