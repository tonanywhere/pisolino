use crate::{
    adapter::{self, AgentAdapter},
    config::Config,
    lifecycle::IdleTimer,
    terminal::{self, Client, Signals, Terminal},
    transport::{Endpoint, Proxy},
    Result,
};
use std::{
    collections::VecDeque,
    ffi::OsString,
    io::{self, Write},
    os::fd::AsRawFd,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const QUEUE_LIMIT: usize = 1024 * 1024;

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
            .min(i32::MAX as u128) as i32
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
    let mut driver = adapter::driver(&config.agent, &agent_args)?;
    drop(agent_args);
    if let Some(args) = driver.passthrough_args() {
        let status = std::process::Command::new(driver.program())
            .args(args)
            .status()
            .map_err(|error| format!("could not run {}: {error}", driver.program()))?;
        std::process::exit(status.code().unwrap_or(1));
    }
    let signals = Signals::install()?;
    let mut terminal = Terminal::capture()?;
    let mut args = driver.initial_args();
    let mut target_hint: Option<Vec<OsString>> = None;
    loop {
        let startup = (|| -> Result<_> {
            let endpoint = Endpoint::new()?;
            driver.prepare(&args)?;
            let current = driver.connected_args(&args, &endpoint.path);
            let client = Client::spawn(driver.program(), &current, terminal.saved())?;
            Ok((endpoint, client))
        })();
        let (endpoint, mut client) = match startup {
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
        let mut adapter = driver.new_adapter();
        terminal.raw()?;
        let result = run_client(
            &config,
            &signals,
            &endpoint,
            driver.as_ref(),
            &mut client,
            &mut adapter,
        );
        let next_args = adapter.resume_args().ok();
        if next_args.is_some() {
            target_hint = next_args.clone();
        }
        drop(client);
        drop(endpoint);
        terminal.restore();
        // Restore TUI modes before returning to the shell or handing off to Shellsaver.
        let _ = terminal::reset_emulator();
        match result {
            Ok(false) => return Ok(()),
            Err(error) => {
                if let Some(args) = target_hint {
                    eprintln!(
                        "Resume manually: {}",
                        manual_command(driver.program(), &args)
                    );
                }
                return Err(error);
            }
            Ok(true) => args = next_args.ok_or("client exited without a resume target")?,
        }
        #[cfg(target_os = "linux")]
        unsafe {
            // Return catalogs and one-time prompt allocations before the idle screen.
            libc::malloc_trim(0);
        }
        if !wake(&config, &signals, &mut terminal, driver.label())? {
            return Ok(());
        }
    }
}

fn run_client(
    config: &Config,
    signals: &Signals,
    endpoint: &Endpoint,
    driver: &dyn adapter::AgentDriver,
    client: &mut Client,
    adapter: &mut Box<dyn AgentAdapter>,
) -> Result<bool> {
    let label = driver.label();
    let mut proxy: Option<Proxy> = None;
    let mut timer = IdleTimer::new(config.timeout);
    let mut input = VecDeque::new();
    let mut output = VecDeque::new();
    let mut buffer = [0u8; 16384];
    let mut exiting: Option<Instant> = None;
    let mut next_exit = Instant::now();
    let debug = std::env::var_os("PISOLINO_DEBUG").is_some();
    let mut last_diagnostics = String::new();
    let mut disconnected_at: Option<Instant> = None;
    loop {
        if proxy.is_none() {
            if let Some(connected) = endpoint.accept(driver.upstream())? {
                *adapter = driver.new_adapter();
                proxy = Some(connected);
                disconnected_at = None;
            }
        }
        if let Some(proxy) = &mut proxy {
            proxy.pump(|incoming, message| {
                if let tungstenite::Message::Text(text) = message {
                    if incoming {
                        adapter.observe_server_text(text.as_str());
                    } else {
                        adapter.prepare_client_text(text);
                    }
                } else if matches!(message, tungstenite::Message::Close(_)) {
                    adapter.invalidate();
                }
            })?;
            if proxy.disconnected() && disconnected_at.is_none() {
                disconnected_at = Some(Instant::now());
            }
        }
        if proxy.as_ref().is_some_and(Proxy::disconnected) {
            proxy = None;
        }
        timer.update(
            adapter.state(),
            adapter
                .resume_target()
                .map(|target| target.session_id.as_str()),
            Instant::now(),
        );
        if debug {
            let diagnostics = adapter.diagnostics();
            if diagnostics != last_diagnostics {
                eprintln!("\r\npisolino debug: {diagnostics}\r");
                last_diagnostics = diagnostics;
            }
        }
        if let Some(status) = client.child.try_wait()? {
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
            if exiting.is_some() && !status.success() {
                return Err(format!("{label} exit failed: {status}").into());
            }
            if !status.success() {
                return Err(format!("{label} client failed: {status}").into());
            }
            return Ok(exiting.is_some());
        }
        let now = Instant::now();
        if disconnected_at.is_some_and(|at| now.duration_since(at) >= Duration::from_secs(5)) {
            return Err(
                format!("{label} transport disconnected and the client did not exit").into(),
            );
        }
        if let Some(started) = exiting {
            if now.duration_since(started) > Duration::from_secs(5) {
                return Err(format!(
                    "{label} did not exit normally within five seconds; automatic resume cancelled"
                )
                .into());
            }
            if now >= next_exit {
                input.extend(adapter.exit_input());
                next_exit = now + Duration::from_millis(250);
            }
        }
        let mut deadline = if exiting.is_some() {
            Some(next_exit)
        } else {
            timer.deadline()
        };
        if let Some(at) = disconnected_at {
            let limit = at + Duration::from_secs(5);
            deadline = Some(deadline.map_or(limit, |deadline| deadline.min(limit)));
        }
        let mut fds = [descriptor(0, 0); 7];
        fds[0] = descriptor(
            0,
            if input.len() < QUEUE_LIMIT && exiting.is_none() {
                libc::POLLIN
            } else {
                0
            },
        );
        fds[1] = descriptor(
            client.master.as_raw_fd(),
            if output.len() < QUEUE_LIMIT {
                libc::POLLIN
            } else {
                0
            } | if !input.is_empty() { libc::POLLOUT } else { 0 },
        );
        fds[2] = descriptor(1, if !output.is_empty() { libc::POLLOUT } else { 0 });
        fds[3] = descriptor(signals.read.as_raw_fd(), libc::POLLIN);
        let mut fd_count = 4;
        if proxy.is_none() {
            fds[fd_count] = descriptor(endpoint.listener.as_raw_fd(), libc::POLLIN);
            fd_count += 1;
        }
        if let Some(proxy) = &proxy {
            for (fd, events) in proxy.fds() {
                fds[fd_count] = descriptor(fd, events);
                fd_count += 1;
            }
        }
        terminal::poll(&mut fds[..fd_count], milliseconds(deadline))?;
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
            let room = buffer.len().min(QUEUE_LIMIT - input.len());
            if let Some(n) = terminal::read(0, &mut buffer[..room])? {
                if n == 0 {
                    return Ok(false);
                }
                timer.input(Instant::now());
                input.extend(&buffer[..n]);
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
        if !input.is_empty() {
            flush(client.master.as_raw_fd(), &mut input)?;
        }
        if !output.is_empty() {
            flush(1, &mut output)?;
        }
        // Process all ready protocol and input events before considering the deadline.
        if exiting.is_none()
            && timer.expired(Instant::now())
            && input.is_empty()
            && fds[0].revents == 0
            && fds[..fd_count].iter().skip(4).all(|fd| fd.revents == 0)
        {
            exiting = Some(Instant::now());
            next_exit = Instant::now();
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

fn wake(config: &Config, signals: &Signals, terminal: &mut Terminal, label: &str) -> Result<bool> {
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
            terminal.restore();
            return Ok(false);
        }
        if fds[0].revents != 0 {
            if let Some(n) = terminal::read(0, &mut bytes)? {
                if n == 0 || bytes[..n].contains(&3) {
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
                        terminal.restore();
                        return Ok(false);
                    }
                }
                terminal.restore();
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
