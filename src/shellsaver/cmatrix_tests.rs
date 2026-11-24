use super::*;
use std::os::unix::fs::PermissionsExt;

#[test]
fn cmatrix_not_ready_without_program() {
    let options = Options {
        path: Some("/nonexistent".into()),
        ..Options::default()
    };
    assert_eq!(
        (SPEC.readiness)(&options),
        Readiness::NotReady("needs cmatrix on PATH")
    );
}

#[test]
fn cmatrix_ready_when_program_is_on_path() {
    let directory = tempfile::tempdir().unwrap();
    let program = directory.path().join("cmatrix");
    std::fs::write(&program, "").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let options = Options {
        path: Some(directory.path().into()),
        ..Options::default()
    };
    assert_eq!((SPEC.readiness)(&options), Readiness::Ready);
}

#[test]
fn cmatrix_command_has_no_arguments() {
    let command = (SPEC.command.unwrap())(&Options::default());
    assert_eq!(command.get_program(), "cmatrix");
    assert_eq!(command.get_args().count(), 0);
}

#[test]
fn cmatrix_is_draw_only() {
    assert_eq!(SPEC.input, Some(InputMode::DrawOnly));
}
