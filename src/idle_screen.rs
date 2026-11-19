use crate::{
    config::Config,
    supervisor::descriptor,
    terminal::{self, Signals, Terminal},
    wake_key::{classify, Verdict},
    Result,
};
use std::{
    io::{self, Write},
    os::fd::AsRawFd,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn terminate_shellsaver(child: &mut std::process::Child) {
    // Give Shellsaver's signal trap time to restore its alternate screen.
    unsafe {
        libc::kill(child.id() as i32, libc::SIGTERM);
    }
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => break,
        }
    }
    if !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = child.kill();
    }
    let _ = child.wait();
}

fn wait_shellsaver(child: &mut std::process::Child, signals: &Signals) -> Result<Option<bool>> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Ok(if status.success() {
                    Some(true)
                } else if status.code() == Some(130) {
                    Some(false)
                } else {
                    None
                });
            }
            Ok(None) => {}
            Err(error) => {
                terminate_shellsaver(child);
                return Err(error.into());
            }
        }
        if let Err(error) = terminal::poll(
            &mut [descriptor(signals.read.as_raw_fd(), libc::POLLIN)],
            -1,
        ) {
            terminate_shellsaver(child);
            return Err(error.into());
        }
        let pending = match signals.drain() {
            Ok(pending) => pending,
            Err(error) => {
                terminate_shellsaver(child);
                return Err(error);
            }
        };
        if pending
            .iter()
            .any(|signal| !matches!(*signal as i32, libc::SIGCHLD | libc::SIGWINCH))
        {
            terminate_shellsaver(child);
            return Ok(Some(false));
        }
    }
}

/// Show the idle screen until the user wakes the session. `false` means exit.
pub fn wait_for_wake(
    config: &Config,
    signals: &Signals,
    terminal: &mut Terminal,
    label: &str,
    wake_input: &[u8],
) -> Result<bool> {
    if !wake_input.is_empty() {
        match classify(wake_input, true) {
            Verdict::Wake => return Ok(true),
            Verdict::Exit => return Ok(false),
            _ => {}
        }
    }
    unsafe {
        libc::tcflush(0, libc::TCIFLUSH);
    }
    if config.shellsaver {
        if let Some(script) = config
            .zsh_root
            .as_ref()
            .map(|root| root.join("tools/shellsaver.zsh"))
            .filter(|path| path.is_file())
        {
            let child = Command::new("zsh")
                .arg("-f")
                .arg(script)
                .arg(&config.scene)
                .stdin(Stdio::inherit())
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit())
                .spawn();
            let Ok(mut child) = child else {
                eprintln!("pisolino: could not launch Shellsaver; using static idle screen");
                return static_wake(signals, terminal, label);
            };
            let result = wait_shellsaver(&mut child, signals);
            terminal.restore();
            let _ = terminal::reset_emulator();
            let _ = terminal::clear_screen();
            match result {
                Ok(Some(resume)) => return Ok(resume),
                Ok(None) => {}
                Err(error) => return Err(error),
            }
        }
        eprintln!("pisolino: Shellsaver unavailable; using static idle screen");
    }
    static_wake(signals, terminal, label)
}

fn clear_static_wake() -> Result<()> {
    let mut stdout = io::stdout();
    stdout.write_all(b"\x1b[1A\r\x1b[2K")?;
    stdout.flush()?;
    Ok(())
}

fn finish_static_wake(terminal: &mut Terminal, wake: bool) -> Result<bool> {
    if wake {
        terminal.restore();
        let _ = terminal::clear_screen();
    } else {
        let cleared = clear_static_wake();
        terminal.restore();
        cleared?;
    }
    Ok(wake)
}

fn static_wake(signals: &Signals, terminal: &mut Terminal, label: &str) -> Result<bool> {
    println!(
        "\r\npisolino: {label} client closed. Press Enter or any letter to resume; Ctrl-C exits."
    );
    io::stdout().flush()?;
    terminal.raw()?;
    const PENDING_LIMIT: usize = 4096;
    let mut pending: Vec<u8> = Vec::new();
    let mut bytes = [0u8; 4096];
    let mut discarding = false;
    loop {
        let mut fds = [
            descriptor(0, libc::POLLIN),
            descriptor(signals.read.as_raw_fd(), libc::POLLIN),
        ];
        terminal::poll(&mut fds, -1)?;
        if fds[1].revents != 0
            && signals
                .drain()?
                .iter()
                .any(|signal| !matches!(*signal as i32, libc::SIGWINCH | libc::SIGCHLD))
        {
            return finish_static_wake(terminal, false);
        }
        if fds[0].revents != 0 {
            let Some(n) = terminal::read(0, &mut bytes)? else {
                continue;
            };
            if n == 0 {
                return finish_static_wake(terminal, false);
            }
            pending.extend_from_slice(&bytes[..n]);
        } else {
            continue;
        }
        loop {
            if discarding {
                if pending.contains(&0x03) {
                    return finish_static_wake(terminal, false);
                }
                pending.clear();
                loop {
                    let mut fds = [
                        descriptor(0, libc::POLLIN),
                        descriptor(signals.read.as_raw_fd(), libc::POLLIN),
                    ];
                    terminal::poll(&mut fds, 50)?;
                    let drained = signals.drain()?;
                    if drained
                        .iter()
                        .any(|signal| !matches!(*signal as i32, libc::SIGWINCH | libc::SIGCHLD))
                    {
                        return finish_static_wake(terminal, false);
                    }
                    if fds[0].revents != 0 {
                        match terminal::read(0, &mut bytes)? {
                            Some(0) => return finish_static_wake(terminal, false),
                            Some(n) => pending.extend_from_slice(&bytes[..n]),
                            None => {}
                        }
                        if pending.contains(&0x03) {
                            return finish_static_wake(terminal, false);
                        }
                        pending.clear();
                        continue;
                    }
                    if drained.is_empty() {
                        discarding = false;
                        break;
                    }
                }
                break;
            }
            match classify(&pending, false) {
                Verdict::Wake => {
                    loop {
                        let mut drain = [descriptor(0, libc::POLLIN)];
                        terminal::poll(&mut drain, 20)?;
                        if drain[0].revents == 0 {
                            break;
                        }
                        if terminal::read(0, &mut bytes)? == Some(0) {
                            return finish_static_wake(terminal, false);
                        }
                    }
                    return finish_static_wake(terminal, true);
                }
                Verdict::Exit => return finish_static_wake(terminal, false),
                Verdict::Ignore => {
                    pending.clear();
                    break;
                }
                Verdict::Incomplete => {
                    if pending.len() > PENDING_LIMIT {
                        pending.clear();
                        discarding = true;
                        break;
                    }
                    let mut drain = [
                        descriptor(0, libc::POLLIN),
                        descriptor(signals.read.as_raw_fd(), libc::POLLIN),
                    ];
                    terminal::poll(&mut drain, 50)?;
                    let drained = signals.drain()?;
                    if drained
                        .iter()
                        .any(|signal| !matches!(*signal as i32, libc::SIGWINCH | libc::SIGCHLD))
                    {
                        return finish_static_wake(terminal, false);
                    }
                    if drain[0].revents == 0 {
                        if !drained.is_empty() {
                            continue;
                        }
                        let verdict = classify(&pending, true);
                        pending.clear();
                        match verdict {
                            Verdict::Wake => return finish_static_wake(terminal, true),
                            Verdict::Exit => return finish_static_wake(terminal, false),
                            _ => break,
                        }
                    }
                    match terminal::read(0, &mut bytes)? {
                        Some(0) => return finish_static_wake(terminal, false),
                        Some(n) => pending.extend_from_slice(&bytes[..n]),
                        None => {}
                    }
                }
            }
        }
    }
}
