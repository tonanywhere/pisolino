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
fn list_marks_selected_from_the_file() {
    let home = tempfile::tempdir().unwrap();
    let path = saved_file(home.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "shellsaver = \"cmatrix\"\n").unwrap();
    let (lines, warning) = match action(
        &args(&["list"]),
        &env_with(&[("HOME", home.path().to_str().unwrap())]),
    ) {
        Ok(Action::List { lines, warning }) => (lines, warning),
        _ => panic!("expected a shellsaver listing"),
    };
    assert!(warning.is_none());
    assert!(lines.iter().any(|line| line.starts_with("* cmatrix: ")));
}

#[test]
fn list_marks_the_default_without_a_choice() {
    let home = tempfile::tempdir().unwrap();
    let (lines, warning) = match action(
        &args(&["list"]),
        &env_with(&[("HOME", home.path().to_str().unwrap())]),
    ) {
        Ok(Action::List { lines, warning }) => (lines, warning),
        _ => panic!("expected a shellsaver listing"),
    };
    assert!(warning.is_none());
    let marked: Vec<_> = lines.iter().filter(|line| line.starts_with('*')).collect();
    assert_eq!(marked, ["* rmatrix: ready"]);
}

#[test]
fn list_warns_about_an_invalid_file_selection() {
    let home = tempfile::tempdir().unwrap();
    let path = saved_file(home.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "shellsaver = \"nope\"\n").unwrap();
    let (lines, warning) = match action(
        &args(&["list"]),
        &env_with(&[("HOME", home.path().to_str().unwrap())]),
    ) {
        Ok(Action::List { lines, warning }) => (lines, warning),
        _ => panic!("list failed instead of warning"),
    };
    let expected = format!("{}: unknown shellsaver", path.display());
    assert_eq!(warning.as_deref(), Some(expected.as_str()));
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
fn list_rejects_the_shellsaver_flag() {
    let error = match action(&args(&["list", "--shellsaver", "cmatrix"]), &env_with(&[])) {
        Err(error) => error.to_string(),
        Ok(_) => panic!("list accepted --shellsaver"),
    };
    assert_eq!(error, "unknown option: --shellsaver");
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

fn set(home: &std::path::Path, name: &str) -> Result<std::path::PathBuf> {
    match action(
        &args(&["set", name]),
        &env_with(&[("HOME", home.to_str().unwrap())]),
    )? {
        Action::Set { path, name } => {
            config::save_shellsaver(&path, &name)?;
            Ok(path)
        }
        _ => panic!("expected a set action"),
    }
}

fn saved_file(home: &std::path::Path) -> std::path::PathBuf {
    home.join(".config/pisolino/config.toml")
}

#[test]
fn set_creates_file() {
    let home = tempfile::tempdir().unwrap();
    let path = set(home.path(), "cmatrix").unwrap();
    assert_eq!(path, saved_file(home.path()));
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("shellsaver = \"cmatrix\""));
}

#[test]
fn set_preserves_other_keys() {
    let home = tempfile::tempdir().unwrap();
    let path = saved_file(home.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "minutes = 20\n# keep me\n").unwrap();
    set(home.path(), "cmatrix").unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("minutes = 20"));
    assert!(text.contains("# keep me"));
    assert!(text.contains("shellsaver = \"cmatrix\""));
}

#[test]
fn set_preserves_pause_setting() {
    let home = tempfile::tempdir().unwrap();
    let path = saved_file(home.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "pause_when_unfocused = false\n").unwrap();
    set(home.path(), "cmatrix").unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("pause_when_unfocused = false"));
    assert!(text.contains("shellsaver = \"cmatrix\""));
}

#[test]
fn set_ends_a_file_without_a_trailing_newline() {
    let home = tempfile::tempdir().unwrap();
    let path = saved_file(home.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "shellsaver = \"static\"").unwrap();
    set(home.path(), "cmatrix").unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.ends_with('\n'));
    assert!(text.contains("shellsaver = \"cmatrix\""));
}

#[test]
fn set_without_home_fails() {
    let environments: [&[(&str, &str)]; 2] = [&[], &[("HOME", "")]];
    for environment in environments {
        let error = match action(&args(&["set", "cmatrix"]), &env_with(environment)) {
            Err(error) => error.to_string(),
            Ok(_) => panic!("set accepted a missing HOME"),
        };
        assert_eq!(error, "HOME is not set");
    }
}

#[test]
fn set_keeps_a_malformed_file_unchanged() {
    let home = tempfile::tempdir().unwrap();
    let path = saved_file(home.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let original = "shellsaver = [\n";
    std::fs::write(&path, original).unwrap();
    let error = match set(home.path(), "cmatrix") {
        Err(error) => error.to_string(),
        Ok(_) => panic!("set rewrote a malformed file"),
    };
    assert!(
        error.starts_with(&format!("{}: ", path.display())),
        "{error}"
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), original);
}

#[test]
fn set_requires_one_name() {
    let home = tempfile::tempdir().unwrap();
    for values in [&["set"][..], &["set", "cmatrix", "extra"][..]] {
        let error = match action(
            &args(values),
            &env_with(&[("HOME", home.path().to_str().unwrap())]),
        ) {
            Err(error) => error.to_string(),
            Ok(_) => panic!("set accepted the wrong number of names"),
        };
        assert_eq!(
            error,
            "expected shellsaver list, shellsaver preview NAME or shellsaver set NAME"
        );
    }
}

#[cfg(unix)]
#[test]
fn set_writes_through_a_symlinked_config() {
    use std::os::unix::fs::PermissionsExt;

    let home = tempfile::tempdir().unwrap();
    let link = saved_file(home.path());
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    let target = home.path().join("dotfiles/config.toml");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, "minutes = 20\n").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert_eq!(
        std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o700
    );
    set(home.path(), "cmatrix").unwrap();
    assert!(std::fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let text = std::fs::read_to_string(target).unwrap();
    assert!(text.contains("minutes = 20"));
    assert!(text.contains("shellsaver = \"cmatrix\""));
}

#[test]
fn set_unknown_name_writes_nothing() {
    let home = tempfile::tempdir().unwrap();
    let error = match set(home.path(), "nope") {
        Err(error) => error.to_string(),
        Ok(_) => panic!("set accepted an unknown shellsaver"),
    };
    assert_eq!(error, "unknown shellsaver: nope");
    assert!(!saved_file(home.path()).exists());

    let path = saved_file(home.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "shellsaver = \"static\"\n").unwrap();
    assert!(set(home.path(), "nope").is_err());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "shellsaver = \"static\"\n"
    );
}
