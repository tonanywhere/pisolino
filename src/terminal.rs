use crate::Result;
use rustix::{
    event::{self, Timespec},
    fs::{fcntl_getfl, fcntl_setfl, open, Mode, OFlags},
    io::{fcntl_setfd, Errno, FdFlags},
    pipe::pipe,
    process::{kill_process_group, Pid, Signal},
    pty::{grantpt, ioctl_tiocgptpeer, openpt, ptsname, unlockpt, OpenptFlags},
    termios::{
        tcgetattr, tcgetwinsize, tcsetattr, tcsetwinsize, OptionalActions, Termios, Winsize,
    },
};
use signal_hook::{
    consts::{SIGCHLD, SIGHUP, SIGINT, SIGQUIT, SIGTERM, SIGWINCH},
    low_level,
    low_level::pipe as signal_pipe,
};
use std::{
    ffi::OsString,
    io::{self, IsTerminal, Write},
    os::{
        fd::{AsFd, OwnedFd},
        unix::process::CommandExt,
    },
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

pub struct Signals {
    pub read: OwnedFd,
    flags: Vec<(i32, Arc<AtomicBool>)>,
    registrations: Vec<signal_hook::SigId>,
}

impl Signals {
    pub fn install() -> Result<Self> {
        let (read, write) = pipe()?;
        nonblocking(&read)?;
        fcntl_setfd(&read, FdFlags::CLOEXEC)?;
        let numbers = [SIGCHLD, SIGWINCH, SIGTERM, SIGHUP, SIGINT, SIGQUIT];
        let mut signals = Self {
            read,
            flags: Vec::with_capacity(numbers.len()),
            registrations: Vec::with_capacity(numbers.len() * 2),
        };
        for signal in numbers {
            let flag = Arc::new(AtomicBool::new(false));
            signals
                .registrations
                .push(signal_hook::flag::register(signal, Arc::clone(&flag))?);
            signals.flags.push((signal, flag));
        }
        for signal in numbers {
            signals
                .registrations
                .push(signal_pipe::register(signal, write.try_clone()?)?);
        }
        for (_, flag) in &signals.flags {
            if flag.load(Ordering::SeqCst) {
                let _ = rustix::io::write(&write, b"X");
            }
        }
        Ok(signals)
    }
    pub fn drain(&self) -> Result<Vec<u8>> {
        let mut drained = [0; 128];
        loop {
            match rustix::io::read(&self.read, &mut drained) {
                Ok(0) => break,
                Ok(_) => {}
                Err(rustix::io::Errno::AGAIN) => break,
                Err(rustix::io::Errno::INTR) => continue,
                Err(error) => return Err(error.into()),
            }
        }
        let mut signals = Vec::new();
        for (signal, flag) in &self.flags {
            if flag.swap(false, Ordering::SeqCst) {
                signals.push(*signal as u8);
            }
        }
        Ok(signals)
    }
}
impl Drop for Signals {
    fn drop(&mut self) {
        for registration in self.registrations.drain(..) {
            low_level::unregister(registration);
        }
    }
}

pub struct Terminal {
    saved: Termios,
    flags: [OFlags; 2],
}
impl Terminal {
    pub fn capture() -> Result<Self> {
        let stdin = io::stdin();
        let stdout = io::stdout();
        if !stdin.is_terminal() || !stdout.is_terminal() {
            return Err("run in an interactive terminal".into());
        }
        Ok(Self {
            saved: tcgetattr(&stdin)?,
            flags: [fcntl_getfl(&stdin)?, fcntl_getfl(&stdout)?],
        })
    }
    pub fn raw(&mut self) -> Result<()> {
        let stdin = io::stdin();
        let mut mode = self.saved.clone();
        mode.make_raw();
        tcsetattr(&stdin, OptionalActions::Now, &mode)?;
        nonblocking(&stdin)?;
        nonblocking(io::stdout())?;
        Ok(())
    }
    pub fn ensure_raw(&mut self) -> Result<()> {
        let current = tcgetattr(io::stdin())?;
        let mut raw = self.saved.clone();
        raw.make_raw();
        if current.input_modes != raw.input_modes
            || current.output_modes != raw.output_modes
            || current.control_modes != raw.control_modes
            || current.local_modes != raw.local_modes
        {
            self.raw()?;
        }
        Ok(())
    }
    pub fn restore(&mut self) {
        let stdin = io::stdin();
        let stdout = io::stdout();
        let _ = tcsetattr(&stdin, OptionalActions::Now, &self.saved);
        let _ = fcntl_setfl(&stdin, self.flags[0]);
        let _ = fcntl_setfl(&stdout, self.flags[1]);
    }
    pub fn saved(&self) -> &Termios {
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
        saved: &Termios,
    ) -> Result<Self> {
        let dimensions = dimensions()?;
        let master = openpt(pty_flags())?;
        grantpt(&master)?;
        unlockpt(&master)?;
        let slave = open_slave(&master)?;
        let _ = tcsetattr(&slave, OptionalActions::Flush, saved);
        let _ = tcsetwinsize(&slave, dimensions);
        nonblocking(&master)?;
        let mut command = Command::new(program);
        command
            .args(args)
            .envs(env.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::from(slave.try_clone()?))
            .stdout(Stdio::from(slave.try_clone()?))
            .stderr(Stdio::from(slave));
        #[allow(unsafe_code)]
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
        tcsetwinsize(&self.master, dimensions()?)?;
        Ok(())
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        if matches!(self.process.try_wait(), Ok(Some(_))) {
            return;
        }
        let pid = Pid::from_child(&self.process);
        let _ = kill_process_group(pid, Signal::HUP);
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            if matches!(self.process.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = kill_process_group(pid, Signal::KILL);
        let _ = self.process.wait();
    }
}

fn dimensions() -> Result<Winsize> {
    Ok(tcgetwinsize(io::stdin())?)
}
fn nonblocking(fd: impl AsFd) -> rustix::io::Result<()> {
    fcntl_setfl(&fd, fcntl_getfl(&fd)? | OFlags::NONBLOCK)
}
fn pty_flags() -> OpenptFlags {
    #[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "netbsd"))]
    let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
    #[cfg(not(any(target_os = "linux", target_os = "freebsd", target_os = "netbsd")))]
    let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY;
    flags
}
fn open_slave(master: &OwnedFd) -> rustix::io::Result<OwnedFd> {
    #[cfg(target_os = "linux")]
    if let Ok(slave) = ioctl_tiocgptpeer(master, pty_flags()) {
        return Ok(slave);
    }
    let name = ptsname(master, Vec::new())?;
    open(
        name.as_c_str(),
        OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
        Mode::empty(),
    )
}

pub fn read(fd: impl AsFd, buffer: &mut [u8]) -> io::Result<Option<usize>> {
    match rustix::io::read(fd, buffer) {
        Ok(n) => Ok(Some(n)),
        Err(Errno::AGAIN | Errno::INTR) => Ok(None),
        Err(Errno::IO) => Ok(Some(0)),
        Err(error) => Err(error.into()),
    }
}
pub fn write(fd: impl AsFd, buffer: &[u8]) -> io::Result<usize> {
    match rustix::io::write(fd, buffer) {
        Ok(n) => Ok(n),
        Err(Errno::AGAIN | Errno::INTR) => Ok(0),
        Err(error) => Err(error.into()),
    }
}
pub fn poll(fds: &mut [event::PollFd<'_>], timeout: Option<Duration>) -> io::Result<()> {
    let timespec = timeout
        .map(Timespec::try_from)
        .transpose()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    match event::poll(fds, timespec.as_ref()) {
        Ok(_) => Ok(()),
        Err(Errno::INTR) => Ok(()),
        Err(error) => Err(error.into()),
    }
}
