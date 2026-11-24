use super::{InputMode, Options, Readiness, Spec};

fn readiness(_: &Options) -> Readiness {
    Readiness::Ready
}

pub const SPEC: Spec = Spec {
    name: "static",
    input: InputMode::OwnKeys,
    readiness,
    command: None,
};
