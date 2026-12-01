use super::{
    ohmyzsh_command, ohmyzsh_readiness, External, InputMode, Options, Readiness, Shellsaver,
};
use std::process::Command;

fn readiness(options: &Options) -> Readiness {
    ohmyzsh_readiness(options)
}

fn command(options: &Options) -> Command {
    ohmyzsh_command(options, "aquarium")
}

pub const SHELLSAVER: Shellsaver = Shellsaver::External(External {
    name: "aquarium",
    readiness,
    command,
    input: InputMode::OwnKeys,
});
