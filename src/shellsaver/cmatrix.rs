use super::{on_path, InputMode, Options, Readiness, Spec};
use std::process::{Command, Stdio};

fn readiness(options: &Options) -> Readiness {
    if on_path(options, "cmatrix") {
        Readiness::Ready
    } else {
        Readiness::NotReady("needs cmatrix on PATH")
    }
}

fn command(_: &Options) -> Command {
    let mut command = Command::new("cmatrix");
    command.stdin(Stdio::null());
    command
}

pub const SPEC: Spec = Spec {
    name: "cmatrix",
    input: InputMode::DrawOnly,
    readiness,
    command: Some(command),
};

#[cfg(test)]
#[path = "cmatrix_tests.rs"]
mod tests;
