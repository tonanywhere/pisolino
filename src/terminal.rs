use crate::Result;
use std::{
    ffi::OsString,
    fs::File,
    io::{self, Write},
    mem::MaybeUninit,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::process::CommandExt,
    },
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicI32, Ordering},
    time::{Duration, Instant},
};

static SIGNAL_FD: AtomicI32 = AtomicI32::new(-1);

extern "C" fn signal_handler(signal: libc::c_int) {
    let fd = SIGNAL_FD.load(Ordering::Relaxed);
    if fd >= 0 {
        let byte = signal as u8;
        unsafe {
            libc::write(fd, &byte as *const u8 as *const libc::c_void, 1);
        }
    }
}

pub struct Signals {
    pub read: OwnedFd,
    _write: OwnedFd,
    previous: Vec<(i32, libc::sigaction)>,
}

impl Signals {
    pub fn install() -> Result<Self> {
        let mut fds = [-1; 2];
        checked(unsafe { libc::pipe(fds.as_mut_ptr()) })?;
        let read = unsafe { OwnedFd::from_raw_fd(fds[0]) };
        let write = unsafe { OwnedFd::from_raw_fd(fds[1]) };
        for fd in [read.as_raw_fd(), write.as_raw_fd()] {
            nonblocking(fd)?;
            cloexec(fd)?;
        }
        let mut result = Self {
            read,
            _write: write,
            previous: Vec::new(),
        };
        SIGNAL_FD.store(result._write.as_raw_fd(), Ordering::Relaxed);
        for signal in [
            libc::SIGCHLD,
            libc::SIGWINCH,
            libc::SIGTERM,
            libc::SIGHUP,
            libc::SIGINT,
            libc::SIGQUIT,
        ] {
            let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
            action.sa_sigaction = signal_handler as *const () as usize;
            unsafe {
                libc::sigemptyset(&mut action.sa_mask);
            }
            let mut old = MaybeUninit::uninit();
            checked(unsafe { libc::sigaction(signal, &action, old.as_mut_ptr()) })?;
            result.previous.push((signal, unsafe { old.assume_init() }));
        }
        Ok(result)
    }
    pub fn drain(&self) -> Result<Vec<u8>> {
        let mut bytes = [0; 128];
        let n = read(self.read.as_raw_fd(), &mut bytes)?;
        Ok(bytes[..n.unwrap_or(0)].to_vec())
    }
}
impl Drop for Signals {
    fn drop(&mut self) {
        for (signal, action) in &self.previous {
            unsafe {
                libc::sigaction(*signal, action, std::ptr::null_mut());
            }
        }
        SIGNAL_FD.store(-1, Ordering::Relaxed);
    }
}

pub struct Terminal {
    saved: libc::termios,
    flags: [i32; 2],
}
impl Terminal {
    pub fn capture() -> Result<Self> {
        if unsafe { libc::isatty(0) } != 1 || unsafe { libc::isatty(1) } != 1 {
            return Err("run in an interactive terminal".into());
        }
        let mut saved = MaybeUninit::uninit();
        checked(unsafe { libc::tcgetattr(0, saved.as_mut_ptr()) })?;
        Ok(Self {
            saved: unsafe { saved.assume_init() },
            flags: [flags(0)?, flags(1)?],
        })
    }
    pub fn raw(&mut self) -> Result<()> {
        let mut mode = self.saved;
        unsafe {
            libc::cfmakeraw(&mut mode);
        }
        checked(unsafe { libc::tcsetattr(0, libc::TCSANOW, &mode) })?;
        nonblocking(0)?;
        nonblocking(1)?;
        Ok(())
    }
    pub fn ensure_raw(&mut self) -> Result<()> {
        let mut current = MaybeUninit::uninit();
        checked(unsafe { libc::tcgetattr(0, current.as_mut_ptr()) })?;
        let current = unsafe { current.assume_init() };
        let mut raw = self.saved;
        unsafe {
            libc::cfmakeraw(&mut raw);
        }
        if current.c_iflag != raw.c_iflag
            || current.c_oflag != raw.c_oflag
            || current.c_cflag != raw.c_cflag
            || current.c_lflag != raw.c_lflag
        {
            self.raw()?;
        }
        Ok(())
    }
    pub fn restore(&mut self) {
        unsafe {
            libc::tcsetattr(0, libc::TCSANOW, &self.saved);
            libc::fcntl(0, libc::F_SETFL, self.flags[0]);
            libc::fcntl(1, libc::F_SETFL, self.flags[1]);
        }
    }
    pub fn saved(&self) -> &libc::termios {
        &self.saved
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        self.restore();
    }
}

pub fn reset_emulator() -> io::Result<()> {
    let mut stdout = io::stdout();
    stdout.write_all(
        b"\x1b[?2026l\x1b[?1049l\x1b[?25h\x1b[?2004l\x1b[?1004l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[0m",
    )?;
    stdout.flush()
}

/// Erase the main screen so a wake relaunch does not flash stale content
/// (previous TUI leftovers, resume hints) between the idle screen and the new
/// client's first render.
pub fn clear_screen() -> io::Result<()> {
    let mut stdout = io::stdout();
    stdout.write_all(b"\x1b[2J\x1b[H")?;
    stdout.flush()
}

pub struct Client {
    pub process: Child,
    pub master: OwnedFd,
}
impl Client {
    pub fn spawn(
        program: &str,
        args: &[OsString],
        env: &[(OsString, OsString)],
        saved: &libc::termios,
    ) -> Result<Self> {
        let mut master = -1;
        let mut slave = -1;
        let dimensions = dimensions()?;
        checked(unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                saved,
                &dimensions,
            )
        })?;
        let master = unsafe { OwnedFd::from_raw_fd(master) };
        let slave = unsafe { File::from_raw_fd(slave) };
        cloexec(master.as_raw_fd())?;
        nonblocking(master.as_raw_fd())?;
        let mut command = Command::new(program);
        command
            .args(args)
            .envs(env.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::from(slave.try_clone()?))
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave));
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let process = command.spawn()?;
        Ok(Self { process, master })
    }
    pub fn resize(&self) -> Result<()> {
        let dimensions = dimensions()?;
        checked(unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ, &dimensions) })?;
        Ok(())
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        if matches!(self.process.try_wait(), Ok(Some(_))) {
            return;
        }
        unsafe {
            libc::kill(-(self.process.id() as i32), libc::SIGHUP);
        }
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            if matches!(self.process.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        unsafe {
            libc::kill(-(self.process.id() as i32), libc::SIGKILL);
        }
        let _ = self.process.wait();
    }
}

pub fn dimensions() -> Result<libc::winsize> {
    let mut size = MaybeUninit::uninit();
    checked(unsafe { libc::ioctl(0, libc::TIOCGWINSZ, size.as_mut_ptr()) })?;
    Ok(unsafe { size.assume_init() })
}
fn checked(result: i32) -> io::Result<i32> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}
fn flags(fd: RawFd) -> io::Result<i32> {
    checked(unsafe { libc::fcntl(fd, libc::F_GETFL) })
}
pub fn nonblocking(fd: RawFd) -> io::Result<()> {
    checked(unsafe { libc::fcntl(fd, libc::F_SETFL, flags(fd)? | libc::O_NONBLOCK) })?;
    Ok(())
}
fn cloexec(fd: RawFd) -> io::Result<()> {
    checked(unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) })?;
    Ok(())
}

pub fn read(fd: RawFd, buffer: &mut [u8]) -> io::Result<Option<usize>> {
    let n = unsafe { libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) };
    if n >= 0 {
        return Ok(Some(n as usize));
    }
    let error = io::Error::last_os_error();
    if matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    ) {
        Ok(None)
    } else if error.raw_os_error() == Some(libc::EIO) {
        Ok(Some(0))
    } else {
        Err(error)
    }
}
pub fn write(fd: RawFd, buffer: &[u8]) -> io::Result<usize> {
    let n = unsafe { libc::write(fd, buffer.as_ptr().cast(), buffer.len()) };
    if n >= 0 {
        return Ok(n as usize);
    }
    let error = io::Error::last_os_error();
    if matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    ) {
        Ok(0)
    } else {
        Err(error)
    }
}
pub fn poll(fds: &mut [libc::pollfd], timeout: i32) -> io::Result<()> {
    let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
    if n < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
