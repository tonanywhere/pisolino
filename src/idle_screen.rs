use crate::{
    shellsaver::{IdleScreen, InputMode},
    terminal::{self, Signals, Terminal},
    wake_key::{classify, focus_change, Focus, Verdict},
    Result,
};
use rustix::{
    event::{self, PollFlags},
    process::{kill_process, Pid, Signal},
    termios::{tcflush, QueueSelector},
};
use signal_hook::consts::{SIGCHLD, SIGWINCH};
use std::{
    io::{self, Write},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

fn set_focus_reporting(enabled: bool) -> io::Result<()> {
    let stdout = io::stdout();
    let sequence: &[u8] = if enabled {
        b"\x1b[?1004h"
    } else {
        b"\x1b[?1004l"
    };
    let mut pending = sequence;
    while !pending.is_empty() {
        let written = terminal::write(&stdout, pending)?;
        if written == 0 {
            let mut poll = [event::PollFd::new(&stdout, PollFlags::OUT)];
            terminal::poll(&mut poll, None)?;
        } else {
            pending = &pending[written..];
        }
    }
    Ok(())
}

fn terminate_shellsaver(child: &mut Child) {
    let pid = Pid::from_child(child);
    let _ = kill_process(pid, Signal::TERM);
    let _ = kill_process(pid, Signal::CONT);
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

fn exit_requested(signals: &[u8]) -> bool {
    signals
        .iter()
        .any(|signal| !matches!(*signal as i32, SIGCHLD | SIGWINCH))
}

fn wait_shellsaver(child: &mut Child, signals: &Signals) -> Result<Option<bool>> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if exit_requested(&signals.drain()?) {
                    return Ok(Some(false));
                }
                return Ok(if status.success() { Some(true) } else { None });
            }
            Ok(None) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                terminate_shellsaver(child);
                return Err(error.into());
            }
        }
        let mut poll = [event::PollFd::new(&signals.read, PollFlags::IN)];
        if let Err(error) = terminal::poll(&mut poll, None) {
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
        if exit_requested(&pending) {
            terminate_shellsaver(child);
            return Ok(Some(false));
        }
    }
}

enum IdleEvent {
    Wake,
    Exit,
    ShellsaverDone,
}

fn wait_idle_event(
    signals: &Signals,
    timeout: Option<Duration>,
    mut shellsaver_done: impl FnMut() -> Result<bool>,
    mut refresh: impl FnMut() -> Result<()>,
    mut on_focus: impl FnMut(Focus) -> Result<()>,
) -> Result<IdleEvent> {
    const PENDING_LIMIT: usize = 4096;
    let mut pending: Vec<u8> = Vec::new();
    let mut bytes = [0u8; 4096];
    let mut discarding = false;
    loop {
        refresh()?;
        if shellsaver_done()? {
            return Ok(IdleEvent::ShellsaverDone);
        }
        let stdin = io::stdin();
        let mut fds = [
            event::PollFd::new(&stdin, PollFlags::IN),
            event::PollFd::new(&signals.read, PollFlags::IN),
        ];
        terminal::poll(&mut fds, timeout)?;
        if !fds[1].revents().is_empty() && exit_requested(&signals.drain()?) {
            return Ok(IdleEvent::Exit);
        }
        if !fds[0].revents().is_empty() {
            let Some(n) = terminal::read(&stdin, &mut bytes)? else {
                continue;
            };
            if n == 0 {
                return Ok(IdleEvent::Exit);
            }
            pending.extend_from_slice(&bytes[..n]);
        } else {
            continue;
        }
        loop {
            if shellsaver_done()? {
                return Ok(IdleEvent::ShellsaverDone);
            }
            if discarding {
                if pending.contains(&0x03) {
                    return Ok(IdleEvent::Exit);
                }
                if let Some(focus) = focus_change(&pending) {
                    on_focus(focus)?;
                }
                pending.clear();
                loop {
                    if shellsaver_done()? {
                        return Ok(IdleEvent::ShellsaverDone);
                    }
                    let stdin = io::stdin();
                    let mut fds = [
                        event::PollFd::new(&stdin, PollFlags::IN),
                        event::PollFd::new(&signals.read, PollFlags::IN),
                    ];
                    terminal::poll(&mut fds, Some(Duration::from_millis(50)))?;
                    let drained = signals.drain()?;
                    if exit_requested(&drained) {
                        return Ok(IdleEvent::Exit);
                    }
                    if !fds[0].revents().is_empty() {
                        match terminal::read(&stdin, &mut bytes)? {
                            Some(0) => return Ok(IdleEvent::Exit),
                            Some(n) => pending.extend_from_slice(&bytes[..n]),
                            None => {}
                        }
                        if pending.contains(&0x03) {
                            return Ok(IdleEvent::Exit);
                        }
                        if let Some(focus) = focus_change(&pending) {
                            on_focus(focus)?;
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
                        let stdin = io::stdin();
                        let mut drain = [event::PollFd::new(&stdin, PollFlags::IN)];
                        terminal::poll(&mut drain, Some(Duration::from_millis(20)))?;
                        if drain[0].revents().is_empty() {
                            break;
                        }
                        if terminal::read(&stdin, &mut bytes)? == Some(0) {
                            return Ok(IdleEvent::Exit);
                        }
                    }
                    return Ok(IdleEvent::Wake);
                }
                Verdict::Exit => return Ok(IdleEvent::Exit),
                Verdict::Ignore => {
                    if let Some(focus) = focus_change(&pending) {
                        on_focus(focus)?;
                    }
                    pending.clear();
                    break;
                }
                Verdict::Incomplete => {
                    if pending.len() > PENDING_LIMIT {
                        if let Some(focus) = focus_change(&pending) {
                            on_focus(focus)?;
                        }
                        pending.clear();
                        discarding = true;
                        break;
                    }
                    let stdin = io::stdin();
                    let mut drain = [
                        event::PollFd::new(&stdin, PollFlags::IN),
                        event::PollFd::new(&signals.read, PollFlags::IN),
                    ];
                    terminal::poll(&mut drain, Some(Duration::from_millis(50)))?;
                    let drained = signals.drain()?;
                    if exit_requested(&drained) {
                        return Ok(IdleEvent::Exit);
                    }
                    if drain[0].revents().is_empty() {
                        if !drained.is_empty() {
                            continue;
                        }
                        let verdict = classify(&pending, true);
                        if matches!(verdict, Verdict::Ignore) {
                            if let Some(focus) = focus_change(&pending) {
                                on_focus(focus)?;
                            }
                        }
                        pending.clear();
                        match verdict {
                            Verdict::Wake => return Ok(IdleEvent::Wake),
                            Verdict::Exit => return Ok(IdleEvent::Exit),
                            _ => break,
                        }
                    }
                    match terminal::read(&stdin, &mut bytes)? {
                        Some(0) => return Ok(IdleEvent::Exit),
                        Some(n) => pending.extend_from_slice(&bytes[..n]),
                        None => {}
                    }
                }
            }
        }
    }
}

fn wait_draw_only_shellsaver(
    child: &mut Child,
    signals: &Signals,
    terminal: &mut Terminal,
    pause_when_unfocused: bool,
) -> Result<Option<bool>> {
    let pid = Pid::from_child(child);
    let mut paused = false;
    let event = wait_idle_event(
        signals,
        Some(Duration::from_millis(100)),
        || match child.try_wait() {
            Ok(Some(_)) => Ok(true),
            Ok(None) => Ok(false),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(false),
            Err(error) => Err(error.into()),
        },
        || terminal.ensure_raw(),
        |focus| {
            if !pause_when_unfocused {
                return Ok(());
            }
            match focus {
                Focus::Out if !paused => {
                    paused = true;
                    let _ = kill_process(pid, Signal::STOP);
                }
                Focus::In if paused => {
                    paused = false;
                    let _ = kill_process(pid, Signal::CONT);
                }
                _ => {}
            }
            Ok(())
        },
    );
    let event = match event {
        Ok(event) => event,
        Err(error) => {
            terminate_shellsaver(child);
            return Err(error);
        }
    };
    match event {
        IdleEvent::Wake => {
            terminate_shellsaver(child);
            Ok(Some(true))
        }
        IdleEvent::Exit => {
            terminate_shellsaver(child);
            Ok(Some(false))
        }
        IdleEvent::ShellsaverDone => {
            if exit_requested(&signals.drain()?) {
                Ok(Some(false))
            } else {
                Ok(None)
            }
        }
    }
}

enum ShellsaverRunResult {
    WakeRequested,
    QuitRequested,
    EndedOnItsOwn,
    LaunchFailed(io::Error),
}

fn run_shellsaver(
    command: &mut Command,
    input: InputMode,
    signals: &Signals,
    terminal: &mut Terminal,
    pause_when_unfocused: bool,
) -> Result<ShellsaverRunResult> {
    command.stdin(match input {
        InputMode::DrawOnly => Stdio::null(),
        InputMode::OwnKeys => Stdio::inherit(),
    });
    if input == InputMode::DrawOnly {
        terminal.raw()?;
        if pause_when_unfocused {
            if let Err(error) = set_focus_reporting(true) {
                let _ = set_focus_reporting(false);
                terminal.restore();
                return Err(error.into());
            }
        }
    }
    let child = command
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            if input == InputMode::DrawOnly {
                if pause_when_unfocused {
                    let _ = set_focus_reporting(false);
                }
                terminal.restore();
            }
            return Ok(ShellsaverRunResult::LaunchFailed(error));
        }
    };
    let result = match input {
        InputMode::DrawOnly => {
            wait_draw_only_shellsaver(&mut child, signals, terminal, pause_when_unfocused)
        }
        InputMode::OwnKeys => wait_shellsaver(&mut child, signals),
    };
    if input == InputMode::DrawOnly && pause_when_unfocused {
        let _ = set_focus_reporting(false);
    }
    terminal.restore();
    let _ = terminal::reset_emulator();
    Ok(match result? {
        Some(true) => ShellsaverRunResult::WakeRequested,
        Some(false) => ShellsaverRunResult::QuitRequested,
        None => ShellsaverRunResult::EndedOnItsOwn,
    })
}

pub fn wait_for_wake(
    idle_screen: &mut IdleScreen,
    signals: &Signals,
    terminal: &mut Terminal,
    label: &str,
    wake_input: &[u8],
    pause_when_unfocused: bool,
) -> Result<bool> {
    if !wake_input.is_empty() {
        match classify(wake_input, true) {
            Verdict::Wake => return Ok(true),
            Verdict::Exit => return Ok(false),
            _ => {}
        }
    }
    let _ = tcflush(io::stdin(), QueueSelector::IFlush);
    let IdleScreen::Program {
        name,
        command,
        input,
    } = idle_screen
    else {
        return static_wake(signals, terminal, label);
    };
    match run_shellsaver(command, *input, signals, terminal, pause_when_unfocused)? {
        ShellsaverRunResult::WakeRequested => {
            let _ = terminal::clear_screen();
            Ok(true)
        }
        ShellsaverRunResult::QuitRequested => {
            let _ = terminal::clear_screen();
            Ok(false)
        }
        ShellsaverRunResult::EndedOnItsOwn => {
            let _ = terminal::clear_screen();
            eprintln!(
                "pisolino: shellsaver {name} exited without waking; using static idle screen"
            );
            static_wake(signals, terminal, label)
        }
        ShellsaverRunResult::LaunchFailed(error) => {
            eprintln!(
                "pisolino: could not launch shellsaver {name}: {error}; using static idle screen"
            );
            static_wake(signals, terminal, label)
        }
    }
}

pub fn preview(mut idle_screen: IdleScreen, pause_when_unfocused: bool) -> Result<()> {
    let signals = Signals::install()?;
    let mut terminal = Terminal::capture()?;
    let _ = tcflush(io::stdin(), QueueSelector::IFlush);
    let IdleScreen::Program {
        name,
        command,
        input,
    } = &mut idle_screen
    else {
        wait_static_screen(
            &signals,
            &mut terminal,
            "pisolino: previewing static. Press Enter or any letter to finish; Ctrl-C exits.",
        )?;
        finish_static_wake(&mut terminal, false)?;
        return Ok(());
    };
    match run_shellsaver(
        command,
        *input,
        &signals,
        &mut terminal,
        pause_when_unfocused,
    )? {
        ShellsaverRunResult::WakeRequested
        | ShellsaverRunResult::QuitRequested
        | ShellsaverRunResult::EndedOnItsOwn => {}
        ShellsaverRunResult::LaunchFailed(error) => {
            return Err(format!("could not launch shellsaver {name}: {error}").into());
        }
    }
    Ok(())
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

fn wait_static_screen(signals: &Signals, terminal: &mut Terminal, message: &str) -> Result<bool> {
    println!("\r\n{message}");
    io::stdout().flush()?;
    terminal.raw()?;
    match wait_idle_event(signals, None, || Ok(false), || Ok(()), |_| Ok(()))? {
        IdleEvent::Wake => Ok(true),
        IdleEvent::Exit => Ok(false),
        IdleEvent::ShellsaverDone => unreachable!("static screen has no shellsaver"),
    }
}

fn static_screen(signals: &Signals, terminal: &mut Terminal, message: &str) -> Result<bool> {
    let wake = wait_static_screen(signals, terminal, message)?;
    finish_static_wake(terminal, wake)
}

fn static_wake(signals: &Signals, terminal: &mut Terminal, label: &str) -> Result<bool> {
    static_screen(
        signals,
        terminal,
        &format!(
            "pisolino: {label} client closed. Press Enter or any letter to wake; Ctrl-C exits."
        ),
    )
}
