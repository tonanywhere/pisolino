use crate::{config, idle_screen, Result};
use std::{ffi::OsString, process::exit};

use super::{listing, resolve, IdleScreen, Options, ResolveError};

pub fn run(args: &[OsString], usage: &str) -> Result<()> {
    let action = action(args, &|name| std::env::var_os(name)).unwrap_or_else(|error| {
        eprintln!("pisolino: {error}\n\n{usage}");
        exit(2);
    });
    match action {
        Action::Help => {
            println!("{usage}");
            Ok(())
        }
        Action::List { lines, warning } => {
            if let Some(warning) = warning {
                eprintln!("pisolino: {warning}");
            }
            for line in lines {
                println!("{line}");
            }
            Ok(())
        }
        Action::Preview { idle_screen } => idle_screen::preview(idle_screen),
    }
}

enum Action {
    Help,
    List {
        lines: Vec<String>,
        warning: Option<String>,
    },
    Preview {
        idle_screen: IdleScreen,
    },
}

fn action(args: &[OsString], env: &impl Fn(&str) -> Option<OsString>) -> Result<Action> {
    if args
        .iter()
        .any(|arg| matches!(arg.to_str(), Some("-h" | "--help")))
    {
        return Ok(Action::Help);
    }
    let mut zsh_root_flag = None;
    let mut words = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--zsh-root") => {
                zsh_root_flag = Some(args.next().ok_or("missing option value")?.clone());
            }
            Some(option) if option.starts_with('-') => {
                return Err(format!("unknown option: {option}").into());
            }
            _ => words.push(arg),
        }
    }
    let options = Options {
        zsh_root: config::zsh_root(zsh_root_flag, env),
        path: env("PATH"),
    };
    match (words.first().and_then(|word| word.to_str()), words.len()) {
        (Some("list"), 1) => {
            let selected = config::resolve(None, "PISOLINO_SHELLSAVER", env, config::shellsaver);
            let warning = selected.as_ref().err().map(|error| error.to_string());
            Ok(Action::List {
                lines: listing(&options, selected.as_deref().unwrap_or("")),
                warning,
            })
        }
        (Some("preview"), 2) => {
            let name = words[1].to_str().ok_or("unknown shellsaver")?;
            match resolve(name, &options) {
                Ok(idle_screen) => Ok(Action::Preview { idle_screen }),
                Err(ResolveError::Unknown) => Err(format!("unknown shellsaver: {name}").into()),
                Err(ResolveError::NotReady(reason)) => {
                    Err(format!("shellsaver {name} is not ready: {reason}").into())
                }
            }
        }
        _ => Err("expected shellsaver list or shellsaver preview NAME".into()),
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
