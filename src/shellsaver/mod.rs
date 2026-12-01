use std::{
    ffi::{OsStr, OsString},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::Command,
};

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

pub struct External {
    pub name: &'static str,
    pub readiness: fn(&Options) -> Readiness,
    pub command: fn(&Options) -> Command,
    pub input: InputMode,
}

pub struct Embedded {
    pub name: &'static str,
    pub draw: fn() -> crate::Result<()>,
}

pub const EMBEDDED_ARG: &str = "__shellsaver";

pub enum Shellsaver {
    Static,
    External(External),
    Embedded(Embedded),
}

impl Shellsaver {
    pub fn name(&self) -> &'static str {
        match self {
            Shellsaver::Static => "static",
            Shellsaver::External(external) => external.name,
            Shellsaver::Embedded(embedded) => embedded.name,
        }
    }

    pub fn readiness(&self, options: &Options) -> Readiness {
        match self {
            Shellsaver::Static => Readiness::Ready,
            Shellsaver::External(external) => (external.readiness)(options),
            Shellsaver::Embedded(_) => embedded_readiness(),
        }
    }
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

pub fn lookup(name: &str) -> Option<&'static Shellsaver> {
    BUILTINS.iter().find(|shellsaver| shellsaver.name() == name)
}

pub fn embedded(name: &OsStr) -> Option<fn() -> crate::Result<()>> {
    BUILTINS.iter().find_map(|shellsaver| match shellsaver {
        Shellsaver::Embedded(embedded) if OsStr::new(embedded.name) == name => Some(embedded.draw),
        _ => None,
    })
}

fn embedded_readiness() -> Readiness {
    if std::fs::symlink_metadata("/proc/self/exe").is_ok() {
        Readiness::Ready
    } else {
        Readiness::NotReady("needs /proc/self/exe")
    }
}

fn embedded_command(name: &'static str) -> Command {
    let mut command = Command::new("/proc/self/exe");
    command.arg(EMBEDDED_ARG).arg(name);
    command
}

pub fn resolve(name: &str, options: &Options) -> Result<IdleScreen, ResolveError> {
    let shellsaver = lookup(name).ok_or(ResolveError::Unknown)?;
    if let Readiness::NotReady(reason) = shellsaver.readiness(options) {
        return Err(ResolveError::NotReady(reason));
    }
    Ok(match shellsaver {
        Shellsaver::Static => IdleScreen::Static,
        Shellsaver::External(external) => IdleScreen::Program {
            name: external.name,
            command: Box::new((external.command)(options)),
            input: external.input,
        },
        Shellsaver::Embedded(embedded) => IdleScreen::Program {
            name: embedded.name,
            command: Box::new(embedded_command(embedded.name)),
            input: InputMode::DrawOnly,
        },
    })
}

pub fn names() -> impl Iterator<Item = &'static str> {
    BUILTINS.iter().map(Shellsaver::name)
}

pub fn listing(options: &Options, selected: &str) -> Vec<String> {
    BUILTINS
        .iter()
        .map(|shellsaver| {
            let marker = if shellsaver.name() == selected {
                '*'
            } else {
                ' '
            };
            let status = match shellsaver.readiness(options) {
                Readiness::Ready => "ready".to_owned(),
                Readiness::NotReady(reason) => reason.to_owned(),
            };
            format!("{marker} {}: {status}", shellsaver.name())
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
