use pisolino::{config::Config, supervisor, Result};

const USAGE: &str = "Usage: pisolino [-v|-V|--version] [--minutes N] [--shellsaver true|false] [--scene NAME] [--zsh-root DIR] -- codex|omp|claude [OPTIONS]\n\nOne Rust supervisor per terminal session. Interactive Codex, OMP, and Claude commands are supervised; non-interactive commands pass through unchanged. Zero minutes disables hibernation. An unsent draft can be discarded. Press any key to resume; Ctrl-C leaves the idle screen.";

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
    if args.first().is_some_and(|arg| arg == "__claude-hook") {
        return pisolino::adapter::claude::relay_main();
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
mod tests {
    use super::{wants_help, wants_version};

    #[test]
    fn only_supervisor_arguments_request_supervisor_help() {
        assert!(wants_help(&["--help", "--", "codex"].map(Into::into)));
        assert!(!wants_help(&["--", "codex", "--help"].map(Into::into)));
        assert!(!wants_help(
            &["--", "codex", "--", "prompt", "--help"].map(Into::into)
        ));
    }

    #[test]
    fn only_supervisor_arguments_request_supervisor_version() {
        for flag in ["-v", "-V", "-version", "--version"] {
            assert!(wants_version(&[flag, "--", "codex"].map(Into::into)));
        }
        assert!(!wants_version(
            &["--", "codex", "--version"].map(Into::into)
        ));
        assert!(!wants_version(&["--", "omp", "-v"].map(Into::into)));
    }
}
