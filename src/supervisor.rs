use crate::{
    adapter::{self, AgentRuntime},
    config::Config,
    debug::DebugTarget,
    idle_screen,
    lifecycle::{Hibernation, IdleTimer},
    shellsaver::{self, IdleScreen, ResolveError},
    terminal::{self, Client, Signals, Terminal},
    Result,
};
use std::{
    collections::VecDeque,
    ffi::OsString,
    io::{self, Write},
    os::{fd::AsRawFd, unix::process::CommandExt},
    time::{Duration, Instant},
};

const QUEUE_LIMIT: usize = 1024 * 1024;
const INTERRUPT_EXIT_WINDOW: Duration = Duration::from_secs(2);
const STDIN: usize = 0;
const CLIENT: usize = 1;
const SIGNALS: usize = 3;
const RUNTIME: usize = 4;

pub(crate) fn descriptor(fd: i32, events: i16) -> libc::pollfd {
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
        adapter::Agent::Unsupervised {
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
    let mut idle_screen = match shellsaver::resolve(
        &config.shellsaver,
        &shellsaver::Options::new(config.zsh_root.clone()),
    ) {
        Ok(idle_screen) => idle_screen,
        Err(ResolveError::NotReady(reason)) => {
            eprintln!(
                "pisolino: shellsaver {} is not ready: {reason}; using static idle screen",
                config.shellsaver
            );
            IdleScreen::Static
        }
        Err(ResolveError::Unknown) => unreachable!("config validates shellsaver names"),
    };
    let signals = Signals::install()?;
    let mut terminal = Terminal::capture()?;
    let mut args = driver.initial_args();
    let mut last_resume_args: Option<Vec<OsString>> = None;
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
            runtime.set_client_pid(client.process.id());
            Ok((client, runtime))
        })();
        let (mut client, mut runtime) = match startup {
            Ok(resources) => resources,
            Err(error) => {
                if let Some(args) = last_resume_args {
                    eprintln!(
                        "Resume this session with\n{}",
                        resume_command(driver.program(), &args)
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
            last_resume_args = next_args.clone();
        }
        let resume_hint = next_args.as_deref().map(|args| driver.resume_hint(args));
        drop(client);
        drop(runtime);
        terminal.restore();
        let _ = terminal::reset_emulator();
        let _ = terminal::clear_screen();
        let wake_input = match result {
            Ok((false, _)) => {
                print_resume_hint(resume_hint.as_deref())?;
                return Ok(());
            }
            Err(error) => {
                if let Some(args) = last_resume_args {
                    eprintln!(
                        "Resume this session with\n{}",
                        resume_command(driver.program(), &args)
                    );
                }
                return Err(error);
            }
            Ok((true, input)) => {
                args = next_args.ok_or("client exited without a resume target")?;
                input
            }
        };
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        unsafe {
            libc::malloc_trim(0);
        }
        if !idle_screen::wait_for_wake(
            &mut idle_screen,
            &signals,
            &mut terminal,
            driver.label(),
            &wake_input,
        )? {
            print_resume_hint(resume_hint.as_deref())?;
            return Ok(());
        }
    }
}

fn read_client_output(
    fd: i32,
    output: &mut VecDeque<u8>,
    buffer: &mut [u8],
) -> Result<Option<usize>> {
    let room = buffer.len().min(QUEUE_LIMIT - output.len());
    let read = terminal::read(fd, &mut buffer[..room])?;
    if let Some(n) = read {
        output.extend(&buffer[..n]);
    }
    Ok(read)
}

fn print_resume_hint(hint: Option<&str>) -> Result<()> {
    let Some(hint) = hint else {
        return Ok(());
    };
    let mut stdout = io::stdout();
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
        timer.update(runtime.state(), runtime.resume_target_id(), Instant::now());
        if !debug.is_off() {
            let diagnostics = runtime.diagnostics();
            if diagnostics != last_diagnostics {
                debug.write(&diagnostics);
                last_diagnostics = diagnostics;
            }
        }
        if let Some(status) = client.process.try_wait()? {
            runtime.pump(&[])?;
            hibernation.observe(runtime.shutdown_status());
            let mut drained = false;
            while !drained || !output.is_empty() {
                if !drained && output.len() < QUEUE_LIMIT {
                    match read_client_output(client.master.as_raw_fd(), &mut output, &mut buffer)? {
                        Some(n) if n > 0 => {}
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
        runtime_revents.extend(fds[RUNTIME..].iter().map(|fd| fd.revents));
        runtime.pump(&runtime_revents)?;
        hibernation.observe(runtime.shutdown_status());

        if fds[SIGNALS].revents != 0 {
            for signal in signals.drain()? {
                match signal as i32 {
                    libc::SIGWINCH => client.resize()?,
                    libc::SIGCHLD => {}
                    _ => return Err("supervisor interrupted; owned client closed".into()),
                }
            }
        }
        if fds[STDIN].revents & (libc::POLLIN | libc::POLLHUP) != 0 {
            let room = buffer
                .len()
                .min(QUEUE_LIMIT.saturating_sub(hibernation.queued()));
            if let Some(n) = terminal::read(0, &mut buffer[..room])? {
                if n == 0 {
                    return Ok((false, Vec::new()));
                }
                let accepted = hibernation.accepted();
                let bytes = &buffer[..n];
                if hibernation.user_input(bytes) {
                    runtime.cancel_shutdown();
                }
                timer.input(Instant::now());
                if !accepted && bytes.contains(&3) {
                    user_interrupt = Some(Instant::now());
                }
            }
        }
        if fds[CLIENT].revents & (libc::POLLIN | libc::POLLHUP) != 0 && output.len() < QUEUE_LIMIT {
            read_client_output(client.master.as_raw_fd(), &mut output, &mut buffer)?;
        }
        if !hibernation.pending().is_empty() {
            let written = terminal::write(client.master.as_raw_fd(), hibernation.pending())?;
            hibernation.wrote(written);
        }
        if !output.is_empty() {
            flush(1, &mut output)?;
        }
        let quiescent = hibernation.pending().is_empty()
            && fds[STDIN].revents == 0
            && fds[RUNTIME..].iter().all(|fd| fd.revents == 0);
        if !hibernation.active()
            && quiescent
            && runtime.state() == adapter::AgentState::Idle
            && timer.expired(Instant::now())
            && !runtime.request_shutdown()?
        {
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

pub fn resume_command(program: &str, args: &[OsString]) -> String {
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
