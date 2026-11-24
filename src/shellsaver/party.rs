use super::{ohmyzsh_command, ohmyzsh_readiness, Options, Readiness, Spec};
use std::process::Command;

fn readiness(options: &Options) -> Readiness {
    ohmyzsh_readiness(options)
}

fn command(options: &Options) -> Command {
    ohmyzsh_command(options, "party")
}

pub const SPEC: Spec = Spec {
    name: "party",
    readiness,
    command: Some(command),
};
