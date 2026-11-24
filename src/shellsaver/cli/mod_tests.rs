use super::*;
use std::ffi::OsString;

fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(|value| OsString::from(*value)).collect()
}

fn env_with(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
    let pairs: Vec<(String, String)> = pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    move |name| {
        pairs
            .iter()
            .find(|(key, _)| key.as_str() == name)
            .map(|(_, value)| value.as_str().into())
    }
}

#[test]
fn list_marks_selected_from_the_environment() {
    let (lines, warning) = match action(
        &args(&["list"]),
        &env_with(&[("PISOLINO_SHELLSAVER", "cmatrix")]),
    ) {
        Ok(Action::List { lines, warning }) => (lines, warning),
        _ => panic!("expected a shellsaver listing"),
    };
    assert!(warning.is_none());
    let marked: Vec<_> = lines.iter().filter(|line| line.starts_with('*')).collect();
    assert_eq!(marked.len(), 1);
    assert!(marked[0].contains(" cmatrix: "));
}

#[test]
fn list_warns_about_an_unknown_selected_name() {
    let (lines, warning) = match action(
        &args(&["list"]),
        &env_with(&[("PISOLINO_SHELLSAVER", "nope")]),
    ) {
        Ok(Action::List { lines, warning }) => (lines, warning),
        _ => panic!("list failed instead of warning"),
    };
    assert_eq!(
        warning.as_deref(),
        Some("PISOLINO_SHELLSAVER: unknown shellsaver")
    );
    assert!(lines.iter().all(|line| !line.starts_with('*')));
}

#[test]
fn shellsaver_help_is_an_action() {
    for values in [
        &["--help"][..],
        &["-h"][..],
        &["list", "-h"][..],
        &["--help", "--bogus"][..],
        &["--bogus", "--help"][..],
    ] {
        assert!(matches!(
            action(&args(values), &env_with(&[])),
            Ok(Action::Help)
        ));
    }
}

#[test]
fn shellsaver_rejects_supervisor_version_flags() {
    let error = match action(&args(&["list", "-v"]), &env_with(&[])) {
        Err(error) => error.to_string(),
        Ok(_) => panic!("shellsaver accepted a supervisor version flag"),
    };
    assert_eq!(error, "unknown option: -v");
}

#[test]
fn zsh_root_flag_wins_over_the_environment() {
    let flag_root = tempfile::tempdir().unwrap();
    let env_root = tempfile::tempdir().unwrap();
    std::fs::create_dir(env_root.path().join("tools")).unwrap();
    std::fs::write(env_root.path().join("tools/shellsaver.zsh"), "").unwrap();
    let env = env_with(&[(
        "PISOLINO_SHELLSAVER_ROOT",
        env_root.path().to_str().unwrap(),
    )]);
    let lines = match action(
        &args(&["--zsh-root", flag_root.path().to_str().unwrap(), "list"]),
        &env,
    ) {
        Ok(Action::List { lines, .. }) => lines,
        _ => panic!("expected a shellsaver listing"),
    };
    assert!(lines
        .iter()
        .any(|line| line.contains(" aquarium: needs tools/shellsaver.zsh in the root")));
}

#[test]
fn missing_zsh_root_value_fails() {
    let error = match action(&args(&["--zsh-root"]), &env_with(&[])) {
        Err(error) => error.to_string(),
        Ok(_) => panic!("accepted a missing --zsh-root value"),
    };
    assert_eq!(error, "missing option value");
}

#[test]
fn preview_unknown_name_fails() {
    let error = match action(&args(&["preview", "nope"]), &env_with(&[])) {
        Err(error) => error.to_string(),
        Ok(_) => panic!("preview accepted an unknown shellsaver name"),
    };
    assert!(error.contains("unknown shellsaver"));
}

#[test]
fn preview_not_ready_fails_with_reason() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().to_str().unwrap();
    let error = match action(&args(&["preview", "cmatrix"]), &env_with(&[("PATH", path)])) {
        Err(error) => error.to_string(),
        Ok(_) => panic!("preview accepted a shellsaver that is not ready"),
    };
    assert_eq!(
        error,
        "shellsaver cmatrix is not ready: needs cmatrix on PATH"
    );
}
