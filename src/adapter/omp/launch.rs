use crate::Result;
use std::{
    ffi::{OsStr, OsString},
    io::Read,
};

pub(super) const MANAGEMENT_COMMANDS: &[&str] = &[
    "acp",
    "auth",
    "auth-broker",
    "auth-gateway",
    "agents",
    "anonymize",
    "bench",
    "browser-relay",
    "cleanse",
    "collab",
    "commit",
    "completions",
    "__complete",
    "compress",
    "config",
    "dry-balance",
    "find",
    "gc",
    "grep",
    "gallery",
    "git",
    "grievances",
    "images",
    "img",
    "if-bench",
    "install",
    "join",
    "login",
    "models",
    "plugin",
    "plugins",
    "predict",
    "ps",
    "say",
    "clip",
    "play",
    "share",
    "session",
    "setup",
    "shell",
    "read",
    "render",
    "skill",
    "skills",
    "ssh",
    "stats",
    "stream",
    "update",
    "usage",
    "tiny-models",
    "token",
    "toks",
    "ttsr",
    "worktree",
    "wt",
    "search",
    "q",
    "web-search",
];

pub(super) const STRING_OPTIONS: &[&str] = &[
    "--cwd",
    "--config",
    "--add-dir",
    "--mode",
    "--fork",
    "--provider",
    "--model",
    "--smol",
    "--slow",
    "--goal",
    "--plan",
    "--prewalk-into",
    "--plan-yolo-into",
    "--max-time",
    "--service-tier",
    "--api-key",
    "--system-prompt",
    "--system-prompt-template",
    "--append-system-prompt",
    "--provider-session-id",
    "--prompt-cache-key",
    "--session-dir",
    "--models",
    "--tools",
    "--thinking",
    "--export",
    "--hook",
    "--extension",
    "-e",
    "--trusted-extension",
    "--plugin-dir",
    "--skills",
    "--approval-mode",
    "--profile",
    "--alias",
];

pub(super) const OPTIONAL_OPTIONS: &[&str] = &["--resume", "-r", "--restore", "--session"];

pub(super) const VALUELESS_OPTIONS: &[&str] = &[
    "--help",
    "-h",
    "--version",
    "-v",
    "--allow-home",
    "--continue",
    "-c",
    "--from-claude",
    "--from-codex",
    "--no-session",
    "--no-tools",
    "--no-lsp",
    "--no-pty",
    "--hide-thinking",
    "--advisor",
    "--external-thinking",
    "--prewalk",
    "--no-prewalk",
    "--plan-yolo",
    "--print",
    "-p",
    "--print-thoughts",
    "--no-extensions",
    "--no-skills",
    "--no-rules",
    "--no-title",
    "--no-ui",
    "--auto-approve",
    "--yolo",
];

pub(super) const ONE_SHOT_OPTIONS: &[&str] = &[
    "--resume",
    "-r",
    "--restore",
    "--session",
    "--continue",
    "-c",
    "--fork",
    "--from-claude",
    "--from-codex",
    "--goal",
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

pub(super) fn consumes_value(name: &str, raw: &str, next: Option<&OsString>) -> bool {
    if raw.starts_with("--") && raw.contains('=') {
        return false;
    }
    if in_table(VALUELESS_OPTIONS, name) {
        return false;
    }
    let Some(next) = next else {
        return false;
    };
    if in_table(STRING_OPTIONS, name) {
        // Upstream's extension-aware parser keeps a flag-looking successor
        // separate for built-ins that can be shadowed by a boolean extension.
        return name != "--plan" || !is_option(next);
    }
    if in_table(OPTIONAL_OPTIONS, name) {
        return !is_option(next) && !next.is_empty();
    }
    name.starts_with("--") && !is_option(next)
}

// The supervisor cannot execute user extensions to obtain their flag metadata.
// Unless discovery is disabled, separate-token built-ins remain shadowable.
pub(super) fn may_load_extensions(args: &[OsString]) -> bool {
    let mut index = 0;
    let mut explicit = false;
    let mut discovery_disabled = false;
    while index < args.len() {
        let Some(value) = args[index].to_str() else {
            index += 1;
            continue;
        };
        if value == "--" {
            break;
        }
        let name = long_option_name(value);
        if matches!(
            name,
            "--extension" | "-e" | "--hook" | "--trusted-extension"
        ) {
            explicit = true;
        }
        if name == "--no-extensions" && !value.contains('=') {
            discovery_disabled = true;
        }
        index += if consumes_value(name, value, args.get(index + 1)) {
            2
        } else {
            1
        };
    }
    explicit || !discovery_disabled
}

pub(super) fn known_value_shadowed(
    name: &str,
    raw: &str,
    next: Option<&OsString>,
    consumed: bool,
    extensions_may_register: bool,
) -> bool {
    if !extensions_may_register || !raw.starts_with("--") || raw.contains('=') {
        return false;
    }
    if in_table(STRING_OPTIONS, name) || in_table(OPTIONAL_OPTIONS, name) {
        return consumed;
    }
    in_table(VALUELESS_OPTIONS, name) && next.is_some_and(|value| !is_option(value))
}

pub(super) fn separate_unknown_value(name: &str, raw: &str, next: Option<&OsString>) -> bool {
    name.starts_with("--")
        && !raw.contains('=')
        && !in_table(STRING_OPTIONS, name)
        && !in_table(VALUELESS_OPTIONS, name)
        && !in_table(OPTIONAL_OPTIONS, name)
        && next.is_some_and(|value| !is_option(value))
}

pub(super) fn direct_option(name: &str) -> bool {
    matches!(
        name,
        "--print" | "-p" | "--mode" | "--export" | "--alias" | "--help" | "-h" | "--version" | "-v"
    )
}

pub(super) fn management_command(value: &str) -> bool {
    in_table(MANAGEMENT_COMMANDS, value)
}

pub(super) fn passthrough(args: &[OsString], stdin_is_tty: bool) -> bool {
    if !stdin_is_tty {
        return true;
    }
    if args.first().and_then(|arg| arg.to_str()) == Some("help") {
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
        if direct_option(name) {
            return true;
        }
        if value.starts_with('-') {
            if consumes_value(name, value, args.get(index + 1)) {
                index += 2;
            } else {
                index += 1;
            }
            continue;
        }
        if !saw_positional && management_command(value) && value != "launch" {
            return true;
        }
        saw_positional = true;
        index += 1;
    }
    false
}

pub(super) fn extension_value_valid(raw: &str, next: Option<&OsString>) -> bool {
    inline_value(raw).is_some_and(|value| !value.is_empty() && !value.starts_with('-'))
        || (inline_value(raw).is_none() && next.is_some_and(|value| !is_option(value)))
}

#[derive(Debug)]
pub(super) struct Launch {
    pub(super) initial: Vec<OsString>,
    pub(super) persistent: Vec<OsString>,
    pub(super) passthrough: bool,
    pub(super) replayable: bool,
    pub(super) trusted_extension: bool,
}

impl Launch {
    pub(super) fn parse(args: &[OsString], stdin_is_tty: bool) -> Result<Self> {
        let passthrough = passthrough(args, stdin_is_tty);
        if passthrough {
            return Ok(Self {
                initial: args.to_vec(),
                persistent: Vec::new(),
                passthrough: true,
                replayable: true,
                trusted_extension: false,
            });
        }
        let mut persistent = Vec::new();
        let mut index = 0;
        let mut replayable = true;
        let mut trusted_extension = false;
        let mut ordinary_extension = false;
        let extensions_may_register = may_load_extensions(args);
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
            if name == "--trusted-extension" {
                trusted_extension = true;
                if !extension_value_valid(value, args.get(index + 1)) {
                    return Err("--trusted-extension requires a non-empty value".into());
                }
            } else if matches!(name, "--extension" | "-e" | "--hook") {
                ordinary_extension = true;
            }
            if name == "--cwd" || in_table(ONE_SHOT_OPTIONS, name) {
                index += if consumed { 2 } else { 1 };
                continue;
            }
            if direct_option(name) {
                index += if consumed { 2 } else { 1 };
                continue;
            }
            if value.starts_with('-') {
                let known = in_table(STRING_OPTIONS, name) || in_table(VALUELESS_OPTIONS, name);
                let shadowed = known_value_shadowed(
                    name,
                    value,
                    args.get(index + 1),
                    consumed,
                    extensions_may_register,
                );
                let ambiguous = separate_unknown_value(name, value, args.get(index + 1));
                if shadowed || ambiguous {
                    replayable = false;
                    index += 2;
                } else if known {
                    persistent.push(arg.clone());
                    if consumed {
                        persistent.push(args[index + 1].clone());
                        index += 2;
                    } else {
                        index += 1;
                    }
                } else {
                    if !value.starts_with("--") {
                        replayable = false;
                    }
                    persistent.push(arg.clone());
                    if consumed {
                        persistent.push(args[index + 1].clone());
                        index += 2;
                    } else {
                        index += 1;
                    }
                }
            } else {
                index += 1;
            }
        }
        if trusted_extension && ordinary_extension {
            return Err(
                "--trusted-extension cannot be combined with --extension, -e, or --hook".into(),
            );
        }
        Ok(Self {
            initial: args.to_vec(),
            persistent,
            passthrough,
            replayable,
            trusted_extension,
        })
    }

    fn extension_flag(&self) -> &'static str {
        if self.trusted_extension {
            "--trusted-extension"
        } else {
            "--extension"
        }
    }
    pub(crate) fn inject_extension(&self, args: &[OsString], path: &OsStr) -> Vec<OsString> {
        let mut injected = args.to_vec();
        let values = [self.extension_flag().into(), path.to_os_string()];
        if let Some(index) = injected.iter().position(|arg| arg == "--") {
            injected.splice(index..index, values);
        } else {
            injected.extend(values);
        }
        injected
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
