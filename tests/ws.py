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
    stream.settimeout(5)
    try:
        stream.connect(path)
        key = base64.b64encode(os.urandom(16)).decode()
        stream.sendall(('GET /rpc HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\n'
                        'Connection: Upgrade\r\nSec-WebSocket-Version: 13\r\n'
                        'Sec-WebSocket-Key: ' + key + '\r\n\r\n').encode())
        assert '101 Switching' in headers(stream)
    except TimeoutError:
        stream.close()
        raise AssertionError('timed out waiting for websocket handshake')
    except Exception:
        stream.close()
        raise
    return stream


def send(stream, payload, masked=False, opcode=1, fin=True):
    if not isinstance(payload, bytes):
        payload = json.dumps(payload).encode()
    n = len(payload)
    bit = 128 if masked else 0
    first = (128 if fin else 0) | opcode
    if n < 126:
        prefix = bytes([first, bit | n])
    elif n < 65536:
        prefix = bytes([first, bit | 126]) + struct.pack('!H', n)
    else:
        prefix = bytes([first, bit | 127]) + struct.pack('!Q', n)
    if masked:
        mask = os.urandom(4)
        prefix += mask
        payload = bytes(byte ^ mask[i % 4] for i, byte in enumerate(payload))
    stream.sendall(prefix + payload)
def send_fragmented(stream, payload, chunk_size=65536, masked=False, ping_every=0):
    if not isinstance(payload, bytes):
        payload = json.dumps(payload).encode()
    chunks = range(0, len(payload), chunk_size)
    for index, start in enumerate(chunks):
        end = min(start + chunk_size, len(payload))
        opcode = 1 if index == 0 else 0
        send(stream, payload[start:end], masked=masked, opcode=opcode,
             fin=end == len(payload))
        if ping_every and end < len(payload) and (index + 1) % ping_every == 0:
            send(stream, b'fixture-ping', masked=masked, opcode=9)



def receive(stream, max_frame=4 * 1024 * 1024, mask_pong=False):
    payload = bytearray()
    expected = None
    while True:
        first, second = exact(stream, 2)
        fin = bool(first & 128)
        opcode = first & 15
        n = second & 127
        if n == 126:
            n = struct.unpack('!H', exact(stream, 2))[0]
        elif n == 127:
            n = struct.unpack('!Q', exact(stream, 8))[0]
        if n > max_frame:
            raise ValueError('fixture frame too large')
        mask = exact(stream, 4) if second & 128 else None
        chunk = exact(stream, n)
        if mask:
            chunk = bytes(byte ^ mask[i % 4] for i, byte in enumerate(chunk))
        if opcode in (8, 9, 10):
            if opcode == 9:
                send(stream, chunk, masked=mask_pong, opcode=10)
            if expected is None:
                return opcode, chunk
            continue
        if expected is None:
            expected = opcode
        elif opcode != 0:
            raise ValueError('fixture fragmented frame opcode')
        payload.extend(chunk)
        if len(payload) > max_frame:
            raise ValueError('fixture frame too large')
        if fin:
            return expected, bytes(payload)
