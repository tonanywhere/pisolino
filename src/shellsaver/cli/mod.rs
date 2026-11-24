use crate::{config, idle_screen, Result};
use std::{ffi::OsString, process::exit};

use super::{listing, lookup, Options, Readiness, Spec};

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
        Action::Preview { spec, options } => idle_screen::preview(spec, &options),
    }
}

enum Action {
    Help,
    List {
        lines: Vec<String>,
        warning: Option<String>,
    },
    Preview {
        spec: &'static Spec,
        options: Options,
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
            let spec = lookup(name).ok_or_else(|| format!("unknown shellsaver: {name}"))?;
            if let Readiness::NotReady(reason) = (spec.readiness)(&options) {
                return Err(format!("shellsaver {name} is not ready: {reason}").into());
            }
            Ok(Action::Preview { spec, options })
        }
        _ => Err("expected shellsaver list or shellsaver preview NAME".into()),
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
