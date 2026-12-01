use super::{
    ohmyzsh_command, ohmyzsh_readiness, External, InputMode, Options, Readiness, Shellsaver,
};
use std::process::Command;

fn readiness(options: &Options) -> Readiness {
    ohmyzsh_readiness(options)
}

fn command(options: &Options) -> Command {
    ohmyzsh_command(options, "hermit")
}

pub const SHELLSAVER: Shellsaver = Shellsaver::External(External {
    name: "hermit",
    readiness,
    command,
    input: InputMode::OwnKeys,
});
