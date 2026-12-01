use super::{on_path, External, InputMode, Options, Readiness, Shellsaver};
use std::process::Command;

fn readiness(options: &Options) -> Readiness {
    if on_path(options, "cmatrix") {
        Readiness::Ready
    } else {
        Readiness::NotReady("needs cmatrix on PATH")
    }
}

fn command(_: &Options) -> Command {
    Command::new("cmatrix")
}

pub const SHELLSAVER: Shellsaver = Shellsaver::External(External {
    name: "cmatrix",
    readiness,
    command,
    input: InputMode::DrawOnly,
});

#[cfg(test)]
#[path = "cmatrix_tests.rs"]
mod tests;
