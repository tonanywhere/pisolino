use crate::{
    adapter::{self, AgentRuntime},
    config::Config,
    debug::DebugTarget,
    lifecycle::{Hibernation, IdleTimer},
    terminal::{self, Client, Signals, Terminal},
    Result,
};
use std::{
    collections::VecDeque,
    ffi::OsString,
    io::{self, Write},
    os::{fd::AsRawFd, unix::process::CommandExt},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const QUEUE_LIMIT: usize = 1024 * 1024;
const INTERRUPT_EXIT_WINDOW: Duration = Duration::from_secs(2);

fn descriptor(fd: i32, events: i16) -> libc::pollfd {
    libc::pollfd {
        fd,
        events,
        revents: 0,
    }
}
fn milliseconds(deadline: Option<Instant>) -> i32 {
    deadline.map_or(-1, |deadline| {
        deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            // A zero poll timeout busy-loops; a real deadline waits at least 1 ms.
            .clamp(1, i32::MAX as u128) as i32
    })
}
fn flush(fd: i32, queue: &mut VecDeque<u8>) -> Result<()> {
    let (front, _) = queue.as_slices();
    if !front.is_empty() {
        let n = terminal::write(fd, front)?;
        queue.drain(..n);
    }
    Ok(())
}

pub fn run(mut config: Config) -> Result<()> {
    let agent_args = std::mem::take(&mut config.args);
    let mut driver = match adapter::agent(&config.agent, &agent_args)? {
        adapter::Agent::Passthrough {
            program,
            args,
            exec,
        } => {
            let mut command = std::process::Command::new(program);
            command.args(args);
            if exec {
                return Err(command.exec().into());
            }
            let status = command
                .status()
                .map_err(|error| format!("could not run {program}: {error}"))?;
            std::process::exit(status.code().unwrap_or(1));
        }
        adapter::Agent::Supervised(driver) => driver,
    };
    drop(agent_args);
    let signals = Signals::install()?;
    let mut terminal = Terminal::capture()?;
    let mut args = driver.initial_args();
    let mut target_hint: Option<Vec<OsString>> = None;
    loop {
        let startup = (|| -> Result<_> {
            let launch = driver.launch(&args)?;
            let client = Client::spawn(
                driver.program(),
                &launch.args,
                &launch.env,
                terminal.saved(),
            )?;
            let mut runtime = launch.runtime;
            runtime.set_child_pid(client.child.id());
            Ok((client, runtime))
        })();
        let (mut client, mut runtime) = match startup {
            Ok(resources) => resources,
            Err(error) => {
                if let Some(args) = target_hint {
                    eprintln!(
                        "Resume manually: {}",
                        manual_command(driver.program(), &args)
                    );
                }
                return Err(error);
            }
        };
        terminal.raw()?;
        let result = run_client(
            &config,
            &signals,
            driver.as_ref(),
            &mut client,
            runtime.as_mut(),
        );
        let next_args = runtime.resume_args().ok();
        if next_args.is_some() {
            target_hint = next_args.clone();
        }
        let final_hint = next_args
            .as_deref()
            .map(|args| driver.final_exit_hint(args));
        drop(client);
        drop(runtime);
        terminal.restore();
        // Restore TUI modes before returning to the shell or handing off to Shellsaver.
        let _ = terminal::reset_emulator();
        let _ = terminal::clear_screen();
        let wake_input = match result {
            Ok((false, _)) => {
                print_final_exit_hint(final_hint.as_deref())?;
                return Ok(());
            }
            Err(error) => {
                if let Some(args) = target_hint {
                    eprintln!(
                        "Resume manually: {}",
                        manual_command(driver.program(), &args)
                    );
                }
                return Err(error);
            }
            Ok((true, input)) => {
                args = next_args.ok_or("client exited without a resume target")?;
                input
            }
        };
        #[cfg(target_os = "linux")]
        unsafe {
            // Return catalogs and one-time prompt allocations before the idle screen.
            libc::malloc_trim(0);
        }
        if !wake(
            &config,
            &signals,
            &mut terminal,
            driver.label(),
            &wake_input,
        )? {
            print_final_exit_hint(final_hint.as_deref())?;
            return Ok(());
        }
    }
}

fn print_final_exit_hint(hint: Option<&str>) -> Result<()> {
    let Some(hint) = hint else {
        return Ok(());
    };
    let mut stdout = io::stdout();
    // Native agent output can restore the alternate screen before its footer,
    // leaving that footer above the supervisor's cursor. The confirmed
    // final-hint path owns this viewport; preserve scrollback with no CSI 3J.
    writeln!(stdout, "\x1b[?6l\x1b[H\x1b[J{hint}")?;
    stdout.flush()?;
    Ok(())
}

fn run_client(
    config: &Config,
    signals: &Signals,
    driver: &dyn adapter::AgentDriver,
    client: &mut Client,
    runtime: &mut dyn AgentRuntime,
) -> Result<(bool, Vec<u8>)> {
    let label = driver.label();
    let mut timer = IdleTimer::new(config.timeout);
    let mut hibernation = Hibernation::default();
    let mut output = VecDeque::new();
    let mut buffer = [0u8; 16384];
    let mut user_interrupt: Option<Instant> = None;
    let mut last_diagnostics = String::new();
    let mut debug = DebugTarget::from_env();
    let mut fds: Vec<libc::pollfd> = Vec::with_capacity(6);
    let mut runtime_revents: Vec<i16> = Vec::with_capacity(2);
    loop {
        timer.update(runtime.state(), runtime.resume_identity(), Instant::now());
        if !debug.is_off() {
            let diagnostics = runtime.diagnostics();
            if diagnostics != last_diagnostics {
                debug.write(&diagnostics);
                last_diagnostics = diagnostics;
            }
        }
        if let Some(status) = client.child.try_wait()? {
            runtime.pump(&[])?;
            hibernation.observe(runtime.shutdown_status());
            let mut drained = false;
            while !drained || !output.is_empty() {
                if !drained && output.len() < QUEUE_LIMIT {
                    let room = buffer.len().min(QUEUE_LIMIT - output.len());
                    match terminal::read(client.master.as_raw_fd(), &mut buffer[..room])? {
                        Some(n) if n > 0 => output.extend(&buffer[..n]),
                        _ => drained = true,
                    }
                }
                flush(1, &mut output)?;
                if !output.is_empty() {
                    terminal::poll(&mut [descriptor(1, libc::POLLOUT)], 1000)?;
                }
            }
            let recent_interrupt =
                user_interrupt.is_some_and(|pressed| pressed.elapsed() <= INTERRUPT_EXIT_WINDOW);
            let hibernate = hibernation.exit_is_hibernation();
            let user_exit =
                (recent_interrupt || hibernate) && runtime.accepts_interrupt_exit(&status);
            if hibernate && !status.success() && !user_exit {
                return Err(format!("{label} exit failed: {status}").into());
            }
            if !status.success() && !user_exit {
                return Err(format!("{label} client failed: {status}").into());
            }
            return Ok((hibernate, hibernation.into_wake_input()));
        }
        if runtime.disconnect_timed_out() {
            return Err(
                format!("{label} transport disconnected and the client did not exit").into(),
            );
        }
        let mut deadline = if hibernation.active() {
            Some(Instant::now() + Duration::from_millis(20))
        } else {
            timer.deadline()
        };
        if runtime.disconnected() {
            let limit = Instant::now() + Duration::from_millis(100);
            deadline = Some(deadline.map_or(limit, |deadline| deadline.min(limit)));
        }
        fds.clear();
        fds.push(descriptor(
            0,
            if hibernation.queued() < QUEUE_LIMIT {
                libc::POLLIN
            } else {
                0
            },
        ));
        fds.push(descriptor(
            client.master.as_raw_fd(),
            if output.len() < QUEUE_LIMIT {
                libc::POLLIN
            } else {
                0
            } | if !hibernation.pending().is_empty() {
                libc::POLLOUT
            } else {
                0
            },
        ));
        fds.push(descriptor(
            1,
            if !output.is_empty() { libc::POLLOUT } else { 0 },
        ));
        fds.push(descriptor(signals.read.as_raw_fd(), libc::POLLIN));
        for runtime_fd in runtime.fds() {
            fds.push(descriptor(runtime_fd.fd, runtime_fd.events));
        }
        terminal::poll(&mut fds, milliseconds(deadline))?;
        runtime_revents.clear();
        runtime_revents.extend(fds[4..].iter().map(|fd| fd.revents));
        runtime.pump(&runtime_revents)?;
        hibernation.observe(runtime.shutdown_status());

        if fds[3].revents != 0 {
            for signal in signals.drain()? {
                match signal as i32 {
                    libc::SIGWINCH => client.resize()?,
                    libc::SIGCHLD => {}
                    _ => return Err("supervisor interrupted; owned client closed".into()),
                }
            }
        }
        if fds[0].revents & (libc::POLLIN | libc::POLLHUP) != 0 {
            let room = buffer
                .len()
                .min(QUEUE_LIMIT.saturating_sub(hibernation.queued()));
            if let Some(n) = terminal::read(0, &mut buffer[..room])? {
                if n == 0 {
                    return Ok((false, Vec::new()));
                }
                let accepted = hibernation.accepted();
                let bytes = &buffer[..n];
                // Terminal replies to the client's own queries arrive alongside
                // its shutdown. They cannot revoke a request already delivered.
                if hibernation.user_input(bytes) {
                    runtime.cancel_shutdown();
                }
                timer.input(Instant::now());
                // Only a recent Ctrl-C excuses the interrupt exit code; an
                // old one must not mask a later spontaneous failure.
                if !accepted && bytes.contains(&3) {
                    user_interrupt = Some(Instant::now());
                }
            }
        }
        if fds[1].revents & (libc::POLLIN | libc::POLLHUP) != 0 && output.len() < QUEUE_LIMIT {
            let room = buffer.len().min(QUEUE_LIMIT - output.len());
            if let Some(n) = terminal::read(client.master.as_raw_fd(), &mut buffer[..room])? {
                if n > 0 {
                    output.extend(&buffer[..n]);
                }
            }
        }
        if !hibernation.pending().is_empty() {
            let written = terminal::write(client.master.as_raw_fd(), hibernation.pending())?;
            hibernation.wrote(written);
        }
        if !output.is_empty() {
            flush(1, &mut output)?;
        }
        let quiescent = hibernation.pending().is_empty()
            && fds[0].revents == 0
            && fds[4..].iter().all(|fd| fd.revents == 0);
        if !hibernation.active()
            && quiescent
            && runtime.state() == adapter::AgentState::Idle
            && timer.expired(Instant::now())
            && !runtime.request_shutdown()?
        {
            // Re-arm: an expired deadline would make poll return immediately.
            timer.input(Instant::now());
        }
        hibernation.observe(runtime.shutdown_status());
        if hibernation.active() {
            if let Some(bytes) = runtime.shutdown_poll(quiescent)? {
                hibernation.shutdown_input(bytes);
            }
            hibernation.observe(runtime.shutdown_status());
        }
    }
}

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

fn wake(
    config: &Config,
    signals: &Signals,
    terminal: &mut Terminal,
    label: &str,
    wake_input: &[u8],
) -> Result<bool> {
    if !wake_input.is_empty() {
        return Ok(!wake_input.contains(&3));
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

fn static_wake(signals: &Signals, terminal: &mut Terminal, label: &str) -> Result<bool> {
    println!("\r\npisolino: {label} client closed. Press any key to resume; Ctrl-C exits.");
    io::stdout().flush()?;
    terminal.raw()?;
    let mut bytes = [0u8; 4096];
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
            clear_static_wake()?;
            terminal.restore();
            return Ok(false);
        }
        if fds[0].revents != 0 {
            if let Some(n) = terminal::read(0, &mut bytes)? {
                if n == 0 || bytes[..n].contains(&3) {
                    clear_static_wake()?;
                    terminal.restore();
                    return Ok(false);
                }
                loop {
                    let mut drain = [descriptor(0, libc::POLLIN)];
                    terminal::poll(&mut drain, 20)?;
                    if drain[0].revents == 0 {
                        break;
                    }
                    if terminal::read(0, &mut bytes)? == Some(0) {
                        clear_static_wake()?;
                        terminal.restore();
                        return Ok(false);
                    }
                }
                terminal.restore();
                let _ = terminal::clear_screen();
                return Ok(true);
            }
        }
    }
}

pub fn manual_command(program: &str, args: &[OsString]) -> String {
    std::iter::once(program.to_owned())
        .chain(
            args.iter()
                .map(|arg| format!("'{}'", arg.to_string_lossy().replace('\'', "'\\''"))),
        )
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
#[path = "supervisor_tests.rs"]
mod tests;
