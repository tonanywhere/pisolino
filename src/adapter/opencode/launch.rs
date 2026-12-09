use crate::Result;
use std::{ffi::OsString, io::Read};

const V1_VALUE_OPTIONS: &[&str] = &[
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

const V2_VALUE_OPTIONS: &[&str] = &["--session", "-s", "--prompt", "-p", "--log-level"];

const V1_BOOLEAN_OPTIONS: &[&str] = &[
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

const V2_BOOLEAN_OPTIONS: &[&str] = &[
    "--continue",
    "-c",
    "--auto",
    "--yolo",
    "--dangerously-skip-permissions",
    "--standalone",
    "--print-logs",
];

const VALUE_OPTIONS: &[&[&str]] = &[V1_VALUE_OPTIONS, V2_VALUE_OPTIONS];
const BOOLEAN_OPTIONS: &[&[&str]] = &[V1_BOOLEAN_OPTIONS, V2_BOOLEAN_OPTIONS];

const SUBCOMMANDS: &[&str] = &[
    "acp",
    "api",
    "mcp",
    "attach",
    "run",
    "generate",
    "debug",
    "console",
    "providers",
    "auth",
    "login",
    "agent",
    "upgrade",
    "update",
    "uninstall",
    "serve",
    "web",
    "models",
    "mini",
    "stats",
    "service",
    "reload",
    "machine",
    "pair",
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

const ONE_SHOT_OPTIONS: &[&str] = &[
    "--continue",
    "-c",
    "--session",
    "-s",
    "--fork",
    "--prompt",
    "-p",
];

const UNSUPERVISED_OPTIONS: &[&str] = &[
    "--help",
    "-h",
    "--version",
    "-v",
    "--pure",
    "--wizard",
    "--completions",
    "--server",
];

const V2_LOG_LEVELS: &[&str] = &[
    "all", "trace", "debug", "info", "warn", "warning", "error", "fatal", "none",
];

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

fn in_group(tables: &[&[&str]], value: &str) -> bool {
    tables.iter().any(|table| in_table(table, value))
}

fn replay_tables(major: u64) -> Option<(&'static [&'static str], &'static [&'static str])> {
    match major {
        1 => Some((V1_VALUE_OPTIONS, V1_BOOLEAN_OPTIONS)),
        2 => Some((V2_VALUE_OPTIONS, V2_BOOLEAN_OPTIONS)),
        _ => None,
    }
}

fn v2_log_level(raw: &str, next: Option<&OsString>, consumed: bool) -> bool {
    let value = match raw.split_once('=') {
        Some((_, value)) => Some(value),
        None if consumed => next.and_then(|token| token.to_str()),
        None => None,
    };
    value.is_some_and(|value| in_table(V2_LOG_LEVELS, value))
}

pub(super) fn replay_supported(options: &[OsString], major: u64) -> bool {
    let Some((values, booleans)) = replay_tables(major) else {
        return false;
    };
    let mut index = 0;
    while index < options.len() {
        let Some(text) = options[index].to_str() else {
            return false;
        };
        let name = long_option_name(text);
        if !in_table(values, name) && !in_table(booleans, name) {
            return false;
        }
        let consumed = consumes_value(name, text, options.get(index + 1));
        if major == 2
            && name == "--log-level"
            && !v2_log_level(text, options.get(index + 1), consumed)
        {
            return false;
        }
        index += if consumed { 2 } else { 1 };
    }
    true
}

fn consumes_value(name: &str, raw: &str, next: Option<&OsString>) -> bool {
    if in_group(VALUE_OPTIONS, name) {
        return !has_inline_value(raw)
            && next.is_some_and(|token| !token.to_string_lossy().starts_with('-'));
    }
    in_group(BOOLEAN_OPTIONS, name)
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
            if !in_group(VALUE_OPTIONS, name) && !in_group(BOOLEAN_OPTIONS, name) {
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
