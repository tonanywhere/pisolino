use super::{
    ohmyzsh_command, ohmyzsh_readiness, InputMode, Options, Readiness, Spec,
};
use std::process::Command;

fn readiness(options: &Options) -> Readiness {
    ohmyzsh_readiness(options)
}

fn command(options: &Options) -> Command {
    ohmyzsh_command(options, "hermit")
}

pub const SPEC: Spec = Spec {
    name: "hermit",
    input: Some(InputMode::OwnKeys),
    readiness,
    command: Some(command),
};
