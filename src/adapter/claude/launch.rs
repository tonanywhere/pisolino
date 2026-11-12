use crate::Result;
use std::{ffi::OsString, io::Read};

// One separate-token value, replayed.
pub(super) const STRING_OPTIONS: &[&str] = &[
    "--agent",
    "--agents",
    "--append-system-prompt",
    "--append-system-prompt-file",
    "--autocompact",
    "--debug-file",
    "--effort",
    "--fallback-model",
    "--model",
    "--permission-mode",
    "--plugin-dir",
    "--plugin-url",
    "--remote-control-session-name-prefix",
    "--setting-sources",
    "--settings",
    "--system-prompt",
    "--system-prompt-file",
    "--system-prompt-snapshot",
    "--teammate-mode",
    "--advisor",
];

// Every following non-dash token belongs to the option, replayed.
pub(super) const VARIADIC_OPTIONS: &[&str] = &[
    "--add-dir",
    "--allowedTools",
    "--allowed-tools",
    "--disallowedTools",
    "--disallowed-tools",
    "--mcp-config",
    "--tools",
    "--betas",
    "--file",
    "--channels",
    "--dangerously-load-development-channels",
];

// No value, replayed.
pub(super) const VALUELESS_OPTIONS: &[&str] = &[
    "--allow-dangerously-skip-permissions",
    "--dangerously-skip-permissions",
    "--ax-screen-reader",
    "--bare",
    "--brief",
    "--chrome",
    "--no-chrome",
    "--disable-slash-commands",
    "--exclude-dynamic-system-prompt-sections",
    "--ide",
    "--restricted",
    "--safe-mode",
    "--strict-mcp-config",
    "--verbose",
];

// A following token is a value only when it is non-empty and not dash-led.
pub(super) const OPTIONAL_OPTIONS: &[&str] = &["--debug", "-d"];

// Session selection is never replayed.
pub(super) const ONE_SHOT_VALUE_OPTIONS: &[&str] = &[
    "--resume",
    "-r",
    "--session-id",
    "--from-pr",
    "--name",
    "-n",
];

pub(super) const ONE_SHOT_FLAGS: &[&str] = &["--continue", "-c", "--fork-session"];

// The session cwd or connection cannot be reproduced, so hibernation is disabled.
pub(super) const NON_REPLAYABLE: &[&str] = &[
    "--worktree",
    "-w",
    "--environment",
    "--remote-control",
    "--rc",
    "--channels",
    "--dangerously-load-development-channels",
];

pub(super) const DIRECT_OPTIONS: &[&str] = &[
    "-p",
    "--print",
    "-h",
    "--help",
    "-v",
    "--version",
    "--bg",
    "--background",
    "--cloud",
    "--remote",
    "--teleport",
    "--desktop",
    "--tmux",
    "--init-only",
    "--exec",
];

pub(super) const SUBCOMMANDS: &[&str] = &[
    "agents",
    "attach",
    "auth",
    "auto-mode",
    "daemon",
    "doctor",
    "gateway",
    "import",
    "install",
    "logs",
    "mcp",
    "plugin",
    "plugins",
    "purge",
    "remote-control",
    "respawn",
    "rm",
    "self-hosted-runner",
    "setup-token",
    "stop",
    "kill",
    "ultrareview",
    "update",
    "upgrade",
    "help",
];

pub(super) fn long_option_name(value: &str) -> &str {
    if value.starts_with("--") {
        value.split_once('=').map_or(value, |(name, _)| name)
    } else {
        value
    }
}

pub(super) fn inline_value(value: &str) -> Option<&str> {
    value
        .starts_with("--")
        .then(|| value.split_once('=').map(|(_, value)| value))
        .flatten()
}

pub(super) fn is_option(value: &OsString) -> bool {
    value.to_str().is_some_and(|value| value.starts_with('-'))
}

pub(super) fn in_table(table: &[&str], value: &str) -> bool {
    table.contains(&value)
}

pub(super) fn optional_value(next: Option<&OsString>) -> bool {
    next.is_some_and(|value| !is_option(value) && !value.is_empty())
}

pub(super) fn consumes_value(name: &str, raw: &str, next: Option<&OsString>) -> bool {
    if inline_value(raw).is_some() {
        return false;
    }
    if in_table(VALUELESS_OPTIONS, name) || in_table(ONE_SHOT_FLAGS, name) {
        return false;
    }
    if in_table(STRING_OPTIONS, name) || in_table(VARIADIC_OPTIONS, name) {
        return next.is_some();
    }
    if in_table(ONE_SHOT_VALUE_OPTIONS, name) {
        return if matches!(name, "--resume" | "-r" | "--from-pr") {
            optional_value(next)
        } else {
            next.is_some()
        };
    }
    if in_table(OPTIONAL_OPTIONS, name) || in_table(NON_REPLAYABLE, name) {
        return optional_value(next);
    }
    false
}

pub(super) fn passthrough(args: &[OsString], stdin_is_tty: bool) -> bool {
    if !stdin_is_tty {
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
        if in_table(DIRECT_OPTIONS, name) {
            return true;
        }
        if value.starts_with('-') {
            if in_table(VARIADIC_OPTIONS, name) && inline_value(value).is_none() {
                // A variadic option owns every following non-option token, so a
                // subcommand name there is a value, not a command.
                index += 1;
                while index < args.len() && !is_option(&args[index]) {
                    index += 1;
                }
                continue;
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
    pub(super) persistent: Vec<OsString>,
    pub(super) passthrough: bool,
    pub(super) replayable: bool,
    pub(super) has_settings: bool,
}

impl Launch {
    pub(super) fn parse(args: &[OsString], stdin_is_tty: bool) -> Result<Self> {
        if passthrough(args, stdin_is_tty) {
            return Ok(Self {
                initial: args.to_vec(),
                persistent: Vec::new(),
                passthrough: true,
                replayable: true,
                has_settings: false,
            });
        }
        let mut persistent = Vec::new();
        let mut replayable = true;
        let mut has_settings = false;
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
            if name == "--settings" {
                has_settings = true;
            }
            let consumed = consumes_value(name, value, args.get(index + 1));
            if in_table(ONE_SHOT_VALUE_OPTIONS, name) || in_table(ONE_SHOT_FLAGS, name) {
                index += if consumed { 2 } else { 1 };
                continue;
            }
            if !value.starts_with('-') {
                index += 1;
                continue;
            }
            if in_table(NON_REPLAYABLE, name) {
                replayable = false;
            }
            if in_table(VARIADIC_OPTIONS, name) {
                persistent.push(arg.clone());
                index += 1;
                // Commander does not enter variadic capture after an inline value;
                // following tokens are prompts and must never be replayed.
                if inline_value(value).is_none() {
                    while index < args.len() && !is_option(&args[index]) {
                        persistent.push(args[index].clone());
                        index += 1;
                    }
                }
            } else if in_table(STRING_OPTIONS, name)
                || in_table(VALUELESS_OPTIONS, name)
                || in_table(OPTIONAL_OPTIONS, name)
                || in_table(NON_REPLAYABLE, name)
            {
                persistent.push(arg.clone());
                if consumed {
                    persistent.push(args[index + 1].clone());
                    index += 2;
                } else {
                    index += 1;
                }
            } else {
                // Unknown arity: the launch is supervised but cannot be replayed.
                if !value.starts_with("--")
                    || (!value.contains('=')
                        && args.get(index + 1).is_some_and(|next| !is_option(next)))
                {
                    replayable = false;
                }
                persistent.push(arg.clone());
                index += 1;
            }
        }
        Ok(Self {
            initial: args.to_vec(),
            persistent,
            passthrough: false,
            replayable,
            has_settings,
        })
    }
}

pub(super) fn launch_auth() -> Result<String> {
    let mut file = std::fs::File::open("/dev/urandom")?;
    let mut bytes = [0u8; 32];
    file.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
