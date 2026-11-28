use crate::Result;
use std::{ffi::OsString, io::Read};

const VALUE_OPTIONS: &[&str] = &[
    "--model",
    "-m",
    "--session",
    "-s",
    "--prompt",
    "--agent",
    "--log-level",
    "--port",
    "--hostname",
    "--mdns-domain",
    "--cors",
    "--replay-limit",
];

const BOOLEAN_OPTIONS: &[&str] = &[
    "--continue",
    "-c",
    "--fork",
    "--auto",
    "--yolo",
    "--dangerously-skip-permissions",
    "--mini",
    "--no-replay",
    "--replay",
    "--demo",
    "--mdns",
    "--no-mdns",
    "--print-logs",
    "--pure",
    "--help",
    "-h",
    "--version",
    "-v",
];

const SUBCOMMANDS: &[&str] = &[
    "acp",
    "mcp",
    "attach",
    "run",
    "generate",
    "debug",
    "console",
    "providers",
    "auth",
    "agent",
    "upgrade",
    "uninstall",
    "serve",
    "web",
    "models",
    "stats",
    "export",
    "import",
    "github",
    "pr",
    "session",
    "plugin",
    "plug",
    "db",
    "completion",
];

const ONE_SHOT_OPTIONS: &[&str] = &["--continue", "-c", "--session", "-s", "--fork", "--prompt"];

const UNSUPERVISED_OPTIONS: &[&str] = &["--help", "-h", "--version", "-v", "--pure"];

fn long_option_name(value: &str) -> &str {
    if value.starts_with("--") {
        value.split_once('=').map_or(value, |(name, _)| name)
    } else {
        value
    }
}

fn has_inline_value(value: &str) -> bool {
    value.starts_with("--") && value.contains('=')
}

fn in_table(table: &[&str], value: &str) -> bool {
    table.contains(&value)
}

fn consumes_value(name: &str, raw: &str, next: Option<&OsString>) -> bool {
    if in_table(VALUE_OPTIONS, name) {
        return !has_inline_value(raw)
            && next.is_some_and(|token| !token.to_string_lossy().starts_with('-'));
    }
    in_table(BOOLEAN_OPTIONS, name)
        && !has_inline_value(raw)
        && next.is_some_and(|token| matches!(token.to_str(), Some("true") | Some("false")))
}

fn unsupervised(args: &[OsString], stdin_is_tty: bool, reporter_blocked: bool) -> bool {
    if !stdin_is_tty || reporter_blocked {
        return true;
    }
    let mut index = 0;
    let mut saw_positional = false;
    while index < args.len() {
        let Some(value) = args[index].to_str() else {
            saw_positional = true;
            index += 1;
            continue;
        };
        if value == "--" {
            break;
        }
        let name = long_option_name(value);
        if in_table(UNSUPERVISED_OPTIONS, name) {
            return true;
        }
        if value.starts_with('-') {
            if !in_table(VALUE_OPTIONS, name) && !in_table(BOOLEAN_OPTIONS, name) {
                return true;
            }
            index += if consumes_value(name, value, args.get(index + 1)) {
                2
            } else {
                1
            };
            continue;
        }
        if !saw_positional && in_table(SUBCOMMANDS, value) {
            return true;
        }
        saw_positional = true;
        index += 1;
    }
    false
}

#[derive(Debug)]
pub(super) struct Launch {
    pub(super) initial: Vec<OsString>,
    pub(super) replayed_options: Vec<OsString>,
    pub(super) unsupervised: bool,
}

impl Launch {
    pub(super) fn parse(
        args: &[OsString],
        stdin_is_tty: bool,
        reporter_blocked: bool,
    ) -> Result<Self> {
        if unsupervised(args, stdin_is_tty, reporter_blocked) {
            return Ok(Self {
                initial: args.to_vec(),
                replayed_options: Vec::new(),
                unsupervised: true,
            });
        }
        let mut replayed_options = Vec::new();
        let mut index = 0;
        while index < args.len() {
            let arg = &args[index];
            let Some(value) = arg.to_str() else {
                index += 1;
                continue;
            };
            if value == "--" {
                break;
            }
            let name = long_option_name(value);
            let consumed = consumes_value(name, value, args.get(index + 1));
            if in_table(ONE_SHOT_OPTIONS, name) {
                index += if consumed { 2 } else { 1 };
                continue;
            }
            if value.starts_with('-') {
                replayed_options.push(arg.clone());
                if consumed {
                    replayed_options.push(args[index + 1].clone());
                    index += 2;
                } else {
                    index += 1;
                }
            } else {
                index += 1;
            }
        }
        Ok(Self {
            initial: args.to_vec(),
            replayed_options,
            unsupervised: false,
        })
    }
}

pub(super) fn launch_token() -> Result<String> {
    let mut file = std::fs::File::open("/dev/urandom")?;
    let mut bytes = [0u8; 32];
    file.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
