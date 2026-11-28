use crate::Result;
use std::{
    ffi::{OsStr, OsString},
    io::Read,
};

const MANAGEMENT_COMMANDS: &[&str] = &[
    "install",
    "remove",
    "uninstall",
    "update",
    "list",
    "config",
    "auth",
    "mcp",
];

const VALUE_OPTIONS: &[&str] = &[
    "--provider",
    "--model",
    "--api-key",
    "--system-prompt",
    "--append-system-prompt",
    "--name",
    "-n",
    "--session",
    "--session-id",
    "--fork",
    "--session-dir",
    "--models",
    "--tools",
    "-t",
    "--exclude-tools",
    "-xt",
    "--thinking",
    "--export",
    "--extension",
    "-e",
    "--skill",
    "--prompt-template",
    "--theme",
];

const CHECKED_VALUE_OPTIONS: &[&str] = &["--mode", "--use-theme", "--tui-mode"];

const VALUELESS_OPTIONS: &[&str] = &[
    "--help",
    "-h",
    "--version",
    "-v",
    "--continue",
    "-c",
    "--resume",
    "-r",
    "--no-session",
    "--no-tools",
    "-nt",
    "--no-builtin-tools",
    "-nbt",
    "--no-extensions",
    "-ne",
    "--no-mcp",
    "--no-skills",
    "-ns",
    "--no-prompt-templates",
    "-np",
    "--no-themes",
    "--no-context-files",
    "-nc",
    "--verbose",
    "--approve",
    "-a",
    "--no-approve",
    "-na",
    "--offline",
];

const ONE_SHOT_OPTIONS: &[&str] = &[
    "--continue",
    "-c",
    "--resume",
    "-r",
    "--session",
    "--session-id",
    "--fork",
    "--name",
    "-n",
];

fn is_option(value: &OsString) -> bool {
    value.to_str().is_some_and(|value| value.starts_with('-'))
}

fn is_attachment(value: &OsString) -> bool {
    value.to_str().is_some_and(|value| value.starts_with('@'))
}

fn in_table(table: &[&str], value: &str) -> bool {
    table.contains(&value)
}

fn consumes_value(name: &str, raw: &str, next: Option<&OsString>) -> bool {
    if raw.starts_with("--") && raw.contains('=') {
        return false;
    }
    if in_table(VALUELESS_OPTIONS, name) {
        return false;
    }
    let Some(next) = next else {
        return false;
    };
    if in_table(VALUE_OPTIONS, name) {
        return true;
    }
    if in_table(CHECKED_VALUE_OPTIONS, name) {
        return !is_option(next);
    }
    name.starts_with("--") && !is_option(next) && !is_attachment(next)
}

fn direct_option(name: &str) -> bool {
    matches!(
        name,
        "--print"
            | "-p"
            | "--mode"
            | "--list-models"
            | "--help"
            | "-h"
            | "--version"
            | "-v"
            | "--no-session"
    )
}

fn management_command(value: &str) -> bool {
    in_table(MANAGEMENT_COMMANDS, value)
}

fn unsupervised(args: &[OsString], stdin_is_tty: bool) -> bool {
    if !stdin_is_tty {
        return true;
    }
    if args
        .first()
        .and_then(|arg| arg.to_str())
        .is_some_and(management_command)
    {
        return true;
    }
    let mut index = 0;
    while index < args.len() {
        let Some(value) = args[index].to_str() else {
            index += 1;
            continue;
        };
        if value == "--" {
            break;
        }
        if value == "--export" {
            if args.get(index + 1).is_some() {
                return true;
            }
            index += 1;
            continue;
        }
        if direct_option(value) {
            return true;
        }
        index += if value.starts_with('-') && consumes_value(value, value, args.get(index + 1)) {
            2
        } else {
            1
        };
    }
    false
}

fn takes_next_value(name: &str) -> bool {
    in_table(VALUE_OPTIONS, name) || in_table(CHECKED_VALUE_OPTIONS, name)
}

fn injection_index(args: &[OsString]) -> usize {
    let mut index = 0;
    let mut last_single = None;
    while index < args.len() {
        let Some(value) = args[index].to_str() else {
            last_single = Some(index);
            index += 1;
            continue;
        };
        if value == "--" {
            return index;
        }
        if consumes_value(value, value, args.get(index + 1)) {
            index += 2;
            last_single = None;
        } else {
            last_single = Some(index);
            index += 1;
        }
    }
    match last_single {
        Some(position) if args[position].to_str().is_some_and(takes_next_value) => position,
        _ => args.len(),
    }
}

#[derive(Debug)]
pub(super) struct Launch {
    pub(super) initial: Vec<OsString>,
    pub(super) replayed_options: Vec<OsString>,
    pub(super) unsupervised: bool,
    pub(super) replayable: bool,
}

impl Launch {
    pub(super) fn parse(args: &[OsString], stdin_is_tty: bool) -> Result<Self> {
        if unsupervised(args, stdin_is_tty) {
            return Ok(Self {
                initial: args.to_vec(),
                replayed_options: Vec::new(),
                unsupervised: true,
                replayable: true,
            });
        }
        let mut replayed_options = Vec::new();
        let mut index = 0;
        let mut replayable = true;
        while index < args.len() {
            let arg = &args[index];
            let Some(value) = arg.to_str() else {
                index += 1;
                continue;
            };
            if value == "--" {
                break;
            }
            let consumed = consumes_value(value, value, args.get(index + 1));
            if in_table(ONE_SHOT_OPTIONS, value) {
                index += if consumed { 2 } else { 1 };
                continue;
            }
            if in_table(VALUE_OPTIONS, value)
                || in_table(CHECKED_VALUE_OPTIONS, value)
                || in_table(VALUELESS_OPTIONS, value)
            {
                replayed_options.push(arg.clone());
                if consumed {
                    replayed_options.push(args[index + 1].clone());
                    index += 2;
                } else {
                    index += 1;
                }
                continue;
            }
            if value.starts_with("--") {
                let next = args.get(index + 1);
                if value.contains('=')
                    || next.is_none()
                    || is_option(next.unwrap())
                    || is_attachment(next.unwrap())
                {
                    replayed_options.push(arg.clone());
                    index += 1;
                } else {
                    replayable = false;
                    index += 2;
                }
                continue;
            }
            if value.starts_with('-') {
                replayable = false;
                index += 1;
                continue;
            }
            index += 1;
        }
        Ok(Self {
            initial: args.to_vec(),
            replayed_options,
            unsupervised: false,
            replayable,
        })
    }

    pub(crate) fn inject_reporter(&self, args: &[OsString], path: &OsStr) -> Vec<OsString> {
        let index = injection_index(args);
        let mut injected = Vec::with_capacity(args.len() + 2);
        injected.extend_from_slice(&args[..index]);
        injected.push("--extension".into());
        injected.push(path.to_os_string());
        injected.extend_from_slice(&args[index..]);
        injected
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
