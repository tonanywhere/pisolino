#![deny(unsafe_code)]

use pisolino::{config::Config, shellsaver, supervisor, Result};

mod init;

fn usage() -> String {
    let names = shellsaver::names().collect::<Vec<_>>().join("|");
    format!(
        "Usage: pisolino [-v|-V|--version] [--minutes N] [--shellsaver {names}] [--zsh-root DIR] -- codex|omp|claude|pi|opencode [OPTIONS]\n       pisolino shellsaver list [--zsh-root DIR]\n       pisolino shellsaver preview NAME [--zsh-root DIR]\n       pisolino shellsaver set NAME\n       pisolino init bash|zsh\n\nOne Rust supervisor per terminal session. Interactive Codex, OMP, Claude, pi, and opencode commands are supervised; non-interactive commands run unsupervised and unchanged. Zero minutes disables hibernation. An unsent draft can be discarded. Press Enter or a key the chosen shellsaver accepts to wake; Ctrl-C leaves the idle screen. shellsaver list shows every built-in and whether it is ready, marking the selected one; shellsaver preview NAME runs one until it ends; shellsaver set NAME saves the choice in ~/.config/pisolino/config.toml.\n\nSettings fall back to the environment: PISOLINO_MINUTES, PISOLINO_SHELLSAVER, and PISOLINO_SHELLSAVER_ROOT or ZSH. The shellsaver also falls back to ~/.config/pisolino/config.toml. Flags win, then the environment, then the config file, then defaults; an empty variable counts as unset."
    )
}

fn main() {
    if let Err(error) = run() {
        eprintln!("pisolino: {error}");
        std::process::exit(1);
    }
}

fn supervisor_arguments(args: &[std::ffi::OsString]) -> &[std::ffi::OsString] {
    let end = args
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(args.len());
    &args[..end]
}

fn wants_help(args: &[std::ffi::OsString]) -> bool {
    supervisor_arguments(args)
        .iter()
        .any(|arg| arg == "--help" || arg == "-h")
}

fn wants_version(args: &[std::ffi::OsString]) -> bool {
    supervisor_arguments(args)
        .iter()
        .any(|arg| arg == "--version" || arg == "-version" || arg == "-v" || arg == "-V")
}

fn embedded_shellsaver(args: &[std::ffi::OsString]) -> Result<()> {
    let Some(draw) = args.first().and_then(|name| shellsaver::embedded(name)) else {
        eprintln!("pisolino: unknown embedded shellsaver");
        std::process::exit(2);
    };
    draw()
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(reporter) = args
        .first()
        .and_then(|arg| pisolino::adapter::reporter(arg))
    {
        return reporter();
    }
    if args
        .first()
        .is_some_and(|arg| arg.to_str() == Some(shellsaver::EMBEDDED_ARG))
    {
        return embedded_shellsaver(&args[1..]);
    }
    if args
        .first()
        .is_some_and(|arg| arg.to_str() == Some("shellsaver"))
    {
        return shellsaver::cli::run(&args[1..], &usage());
    }
    if args.first().is_some_and(|arg| arg.to_str() == Some("init")) {
        return init::run(&args[1..]);
    }
    if wants_help(&args) {
        println!("{}", usage());
        return Ok(());
    }
    if wants_version(&args) {
        println!("pisolino@{}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let config = Config::parse(args).unwrap_or_else(|error| {
        eprintln!("pisolino: {error}\n\n{}", usage());
        std::process::exit(2);
    });
    supervisor::run(config)
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
