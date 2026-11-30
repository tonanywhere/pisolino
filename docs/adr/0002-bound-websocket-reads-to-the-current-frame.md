# Bound WebSocket reads to the current frame

## Context

The Codex adapter's WebSocket proxy can reset a connection between frames.
A buffered reader that reads ahead would hold bytes of the next frame, and a
reset would discard them.

## Decision

`BoundedStream` bounds every socket read to the current frame. During the
handshake it peeks Unix sockets natively and consumes exactly through the HTTP
terminator. Once framing starts, it reads only the frame header and then the
exact payload length.

## Consequences

A reset never discards a byte that belongs to a later frame. Reads are smaller
and more frequent than with a read-ahead buffer.
