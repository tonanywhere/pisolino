use std::{ffi::OsString, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

pub mod cli;

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub zsh_root: Option<PathBuf>,
    pub path: Option<OsString>,
}

impl Options {
    pub fn new(zsh_root: Option<PathBuf>) -> Self {
        Self {
            zsh_root,
            path: std::env::var_os("PATH"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readiness {
    Ready,
    NotReady(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputMode {
    DrawOnly,
    OwnKeys,
}

pub struct Spec {
    pub name: &'static str,
    pub input: Option<InputMode>,
    pub readiness: fn(&Options) -> Readiness,
    pub command: Option<fn(&Options) -> Command>,
}

pub enum IdleScreen {
    Static,
    Program {
        name: &'static str,
        command: Box<Command>,
        input: InputMode,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolveError {
    Unknown,
    NotReady(&'static str),
}

include!(concat!(env!("OUT_DIR"), "/shellsavers.rs"));

pub fn lookup(name: &str) -> Option<&'static Spec> {
    BUILTINS.iter().find(|spec| spec.name == name)
}

pub fn resolve(name: &str, options: &Options) -> Result<IdleScreen, ResolveError> {
    let spec = lookup(name).ok_or(ResolveError::Unknown)?;
    let Some(input) = spec.input else {
        return Ok(IdleScreen::Static);
    };
    match (spec.readiness)(options) {
        Readiness::Ready => {}
        Readiness::NotReady(reason) => return Err(ResolveError::NotReady(reason)),
    }
    let command = spec
        .command
        .expect("a program shellsaver declares a command");
    Ok(IdleScreen::Program {
        name: spec.name,
        command: Box::new(command(options)),
        input,
    })
}

pub fn names() -> impl Iterator<Item = &'static str> {
    BUILTINS.iter().map(|spec| spec.name)
}

pub fn listing(options: &Options, selected: &str) -> Vec<String> {
    BUILTINS
        .iter()
        .map(|spec| {
            let marker = if spec.name == selected { '*' } else { ' ' };
            let status = match (spec.readiness)(options) {
                Readiness::Ready => "ready".to_owned(),
                Readiness::NotReady(reason) => reason.to_owned(),
            };
            format!("{marker} {}: {status}", spec.name)
        })
        .collect()
}

fn on_path(options: &Options, program: &str) -> bool {
    let Some(path) = options.path.as_deref() else {
        return false;
    };
    std::env::split_paths(path).any(|directory| {
        let candidate = directory.join(program);
        candidate.is_file()
            && candidate
                .metadata()
                .is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
    })
}

fn ohmyzsh_script(options: &Options) -> Option<PathBuf> {
    options
        .zsh_root
        .as_ref()
        .map(|root| root.join("tools/shellsaver.zsh"))
        .filter(|script| script.is_file())
}

fn ohmyzsh_readiness(options: &Options) -> Readiness {
    if options.zsh_root.is_none() {
        return Readiness::NotReady("needs an Oh My Zsh root with tools/shellsaver.zsh");
    }
    if ohmyzsh_script(options).is_none() {
        return Readiness::NotReady("needs tools/shellsaver.zsh in the root");
    }
    Readiness::Ready
}

fn ohmyzsh_command(options: &Options, scene: &str) -> Command {
    let root = options
        .zsh_root
        .as_ref()
        .expect("readiness requires an Oh My Zsh root");
    let mut command = Command::new("zsh");
    command
        .arg("-f")
        .arg(root.join("tools/shellsaver.zsh"))
        .arg(scene);
    command
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
