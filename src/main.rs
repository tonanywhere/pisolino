use agent_idle::{config::Config, supervisor, Result};

fn main() {
    if let Err(error) = run() {
        eprintln!("agent-idle: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("Usage: agent-idle [--minutes N] [--shellsaver true|false] [--scene NAME] [--zsh-root DIR] -- codex [OPTIONS]\n\nOne Rust supervisor per terminal session. Zero minutes disables hibernation. Non-interactive Codex commands pass through unchanged. An unsent draft can be discarded. Press any key to resume; Ctrl-C leaves the idle screen.");
        return Ok(());
    }
    supervisor::run(Config::parse(args)?)
}
