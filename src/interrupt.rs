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
#[path = "interrupt_tests.rs"]
mod tests;
