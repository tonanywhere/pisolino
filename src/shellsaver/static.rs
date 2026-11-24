use super::{Options, Readiness, Spec};

fn readiness(_: &Options) -> Readiness {
    Readiness::Ready
}

pub const SPEC: Spec = Spec {
    name: "static",
    input: None,
    readiness,
    command: None,
};
