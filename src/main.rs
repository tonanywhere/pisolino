use pisolino::{config::Config, supervisor, Result};

fn main() {
    if let Err(error) = run() {
        eprintln!("pisolino: {error}");
        std::process::exit(1);
    }
}

fn wants_help(args: &[std::ffi::OsString]) -> bool {
    let end = args
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(args.len());
    args[..end].iter().any(|arg| arg == "--help" || arg == "-h")
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "__claude-hook") {
        return pisolino::adapter::claude::relay_main();
    }
    if wants_help(&args) {
        println!("Usage: pisolino [--minutes N] [--shellsaver true|false] [--scene NAME] [--zsh-root DIR] -- codex|omp|claude [OPTIONS]\n\nOne Rust supervisor per terminal session. Interactive Codex, OMP, and Claude commands are supervised; non-interactive commands pass through unchanged. Zero minutes disables hibernation. An unsent draft can be discarded. Press any key to resume; Ctrl-C leaves the idle screen.");
        return Ok(());
    }
    supervisor::run(Config::parse(args)?)
}

#[cfg(test)]
mod tests {
    use super::wants_help;

    #[test]
    fn only_supervisor_arguments_request_supervisor_help() {
        assert!(wants_help(&["--help", "--", "codex"].map(Into::into)));
        assert!(!wants_help(&["--", "codex", "--help"].map(Into::into)));
        assert!(!wants_help(
            &["--", "codex", "--", "prompt", "--help"].map(Into::into)
        ));
    }
}
