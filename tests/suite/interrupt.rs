use crate::interrupt::*;
use std::io::{self, Cursor, Read, Write};

struct InterruptedOnce {
    data: Cursor<Vec<u8>>,
    read: bool,
    write: bool,
    flush: bool,
}

impl Read for InterruptedOnce {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if std::mem::take(&mut self.read) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        self.data.read(buffer)
    }
}

impl Write for InterruptedOnce {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if std::mem::take(&mut self.write) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        self.data.write(&buffer[..buffer.len().min(1)])
    }

    fn flush(&mut self) -> io::Result<()> {
        if std::mem::take(&mut self.flush) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(())
    }
}

#[test]
fn interrupted_io_preserves_bytes_across_partial_writes() {
    let mut stream = InterruptSafe(InterruptedOnce {
        data: Cursor::new(Vec::new()),
        read: true,
        write: true,
        flush: true,
    });
    assert_eq!(stream.write(b"one request").unwrap(), 1);
    stream.write_all(b"ne request").unwrap();
    stream.flush().unwrap();
    stream.0.data.set_position(0);
    let mut first = [0; 3];
    assert_eq!(stream.read(&mut first).unwrap(), 3);
    assert_eq!(&first, b"one");
    let mut received = String::from("one");
    stream.read_to_string(&mut received).unwrap();
    assert_eq!(received, "one request");
}

#[test]
fn non_interruption_errors_are_not_retried() {
    let mut attempts = 0;
    let result: io::Result<()> = retry(|| {
        attempts += 1;
        Err(io::ErrorKind::TimedOut.into())
    });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert_eq!(attempts, 1);
}
