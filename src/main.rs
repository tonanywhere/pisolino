use pisolino::{config::Config, supervisor, Result};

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
        .any(|arg| arg == "--version" || arg == "-v")
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if wants_help(&args) {
        println!("Usage: pisolino [-v|--version] [--minutes N] [--shellsaver true|false] [--scene NAME] [--zsh-root DIR] -- codex|omp [OPTIONS]\n\nOne Rust supervisor per terminal session. Interactive Codex and OMP commands are supervised; non-interactive commands pass through unchanged. Zero minutes disables hibernation. An unsent draft can be discarded. Press any key to resume; Ctrl-C leaves the idle screen.");
        return Ok(());
    }
    if wants_version(&args) {
        println!("pisolino@{}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    supervisor::run(Config::parse(args)?)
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
        assert!(wants_version(&["-v", "--", "codex"].map(Into::into)));
        assert!(wants_version(&["--version", "--", "omp"].map(Into::into)));
        assert!(!wants_version(
            &["--", "codex", "--version"].map(Into::into)
        ));
        assert!(!wants_version(&["--", "omp", "-v"].map(Into::into)));
    }
}
