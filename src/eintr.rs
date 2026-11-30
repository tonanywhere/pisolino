use std::{
    io::{self, Read, Write},
    ops::Deref,
    os::fd::{AsFd, BorrowedFd},
};

pub(crate) fn retry_eintr<T>(mut operation: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        match operation() {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => return result,
        }
    }
}

pub(crate) struct EintrRetry<S>(pub S);

impl<S> Deref for EintrRetry<S> {
    type Target = S;

    fn deref(&self) -> &S {
        &self.0
    }
}

impl<S: AsFd> AsFd for EintrRetry<S> {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

impl<S: Read> Read for EintrRetry<S> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        retry_eintr(|| self.0.read(buffer))
    }
}

impl<S: Write> Write for EintrRetry<S> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        retry_eintr(|| self.0.write(buffer))
    }

    fn flush(&mut self) -> io::Result<()> {
        retry_eintr(|| self.0.flush())
    }
}

#[cfg(test)]
#[path = "eintr_tests.rs"]
mod tests;
