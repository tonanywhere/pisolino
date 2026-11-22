use pisolino::{config::Config, supervisor, Result};

const USAGE: &str = "Usage: pisolino [-v|-V|--version] [--minutes N] [--shellsaver VALUE] [--scene NAME] [--zsh-root DIR] -- codex|omp|claude|pi|opencode [OPTIONS]\n\nOne Rust supervisor per terminal session. Interactive Codex, OMP, Claude, pi, and opencode commands are supervised; non-interactive commands pass through unchanged. Zero minutes disables hibernation. An unsent draft can be discarded. Press Enter or any letter to resume; Ctrl-C leaves the idle screen.\n\nSettings fall back to the environment: PISOLINO_MINUTES, PISOLINO_SHELLSAVER, PISOLINO_SCENE, and PISOLINO_SHELLSAVER_ROOT or ZSH. Flags win; an empty variable counts as unset.";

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

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(helper) = args.first().and_then(|arg| pisolino::adapter::helper(arg)) {
        return helper();
    }
    if wants_help(&args) {
        println!("{USAGE}");
        return Ok(());
    }
    if wants_version(&args) {
        println!("pisolino@{}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let config = Config::parse(args).unwrap_or_else(|error| {
        eprintln!("pisolino: {error}\n\n{USAGE}");
        std::process::exit(2);
    });
    supervisor::run(config)
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
