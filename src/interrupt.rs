use std::{
    io::{self, Read, Write},
    ops::Deref,
};

pub(crate) fn retry<T>(mut operation: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        match operation() {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => return result,
        }
    }
}

// Retry below WebSocket framing: retrying send() could duplicate a queued message.
pub(crate) struct InterruptSafe<S>(pub S);

impl<S> Deref for InterruptSafe<S> {
    type Target = S;

    fn deref(&self) -> &S {
        &self.0
    }
}

impl<S: Read> Read for InterruptSafe<S> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        retry(|| self.0.read(buffer))
    }
}

impl<S: Write> Write for InterruptSafe<S> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        retry(|| self.0.write(buffer))
    }

    fn flush(&mut self) -> io::Result<()> {
        retry(|| self.0.flush())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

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
}
