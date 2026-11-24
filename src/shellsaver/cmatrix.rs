use super::{on_path, Options, Readiness, Spec};
use std::process::Command;

fn readiness(options: &Options) -> Readiness {
    if on_path(options, "cmatrix") {
        Readiness::Ready
    } else {
        Readiness::NotReady("needs cmatrix on PATH")
    }
}

fn command(_: &Options) -> Command {
    let mut command = Command::new("cmatrix");
    command.arg("-s");
    command
}

pub const SPEC: Spec = Spec {
    name: "cmatrix",
    readiness,
    command: Some(command),
};

#[cfg(test)]
#[path = "cmatrix_tests.rs"]
mod tests;
