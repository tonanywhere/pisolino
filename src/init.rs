use crate::Result;
use std::{ffi::OsString, process::exit};

const USAGE: &str = "Usage: pisolino init bash|zsh";
const BASH: &str = include_str!("../shells/bash/pisolino.bash");
const ZSH: &str = include_str!("../shells/zsh/pisolino.plugin.zsh");

pub fn run(args: &[OsString]) -> Result<()> {
    let action = action(args).unwrap_or_else(|error| {
        eprintln!("pisolino: {error}\n\n{USAGE}");
        exit(2);
    });
    match action {
        Action::Help => println!("{USAGE}"),
        Action::Wrapper(wrapper) => print!("{wrapper}"),
    }
    Ok(())
}

#[derive(Debug)]
enum Action {
    Help,
    Wrapper(&'static str),
}

fn action(args: &[OsString]) -> Result<Action> {
    if args
        .iter()
        .any(|arg| matches!(arg.to_str(), Some("-h" | "--help")))
    {
        return Ok(Action::Help);
    }
    let mut words = args.iter();
    let shell = words
        .next()
        .and_then(|arg| arg.to_str())
        .ok_or("expected bash or zsh")?;
    if let Some(extra) = words.next() {
        return Err(format!("unexpected argument: {}", extra.to_string_lossy()).into());
    }
    match shell {
        "bash" => Ok(Action::Wrapper(BASH)),
        "zsh" => Ok(Action::Wrapper(ZSH)),
        option if option.starts_with('-') => Err(format!("unknown option: {option}").into()),
        shell => Err(format!("unknown shell: {shell}").into()),
    }
}

#[cfg(test)]
#[path = "init_tests.rs"]
mod tests;
