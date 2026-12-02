use super::*;
use crate::Result;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

fn parse_with_home(args: &[&str], environment: &[(&str, &str)], home: &Path) -> Result<Config> {
    let home = home.to_path_buf();
    Config::parse_with(args.iter().map(Into::into).collect(), |name| {
        if name == "HOME" {
            return Some(home.clone().into_os_string());
        }
        environment
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).into())
    })
}

fn parse_with(args: &[&str], environment: &[(&str, &str)]) -> Result<Config> {
    let home = tempfile::tempdir().unwrap();
    parse_with_home(args, environment, home.path())
}

fn parse(args: &[&str]) -> Result<Config> {
    parse_with(args, &[])
}

fn write_config(home: &Path, text: &str) -> PathBuf {
    let path = home.join(CONFIG_FILE);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

fn parse_minutes(minutes: &str) -> Result<Config> {
    parse(&["--minutes", minutes, "--", "codex"])
}

#[test]
fn unrecognized_supervisor_words_report_command_or_option() {
    fn error(args: &[&str]) -> String {
        parse(args).unwrap_err().to_string()
    }
    assert_eq!(error(&["frobnicate"]), "unknown command: frobnicate");
    assert_eq!(error(&["--bogus", "value"]), "unknown option: --bogus");
    assert_eq!(error(&["--minutes"]), "missing option value");
}

#[test]
fn timers_are_finite_nonnegative_durations() {
    assert_eq!(parse_minutes("0").unwrap().timeout, Duration::ZERO);
    assert_eq!(
        parse_minutes("0.1").unwrap().timeout,
        Duration::from_secs(6)
    );
    for value in ["-1", "NaN", "inf", "1e300", "no"] {
        assert!(parse_minutes(value).is_err());
    }
}

#[test]
fn arguments_remain_literal() {
    let config = parse(&["--", "codex", "-C", "/tmp/a b;$(false)"]).unwrap();
    assert_eq!(config.args[1], "/tmp/a b;$(false)");
}

#[test]
fn shellsaver_defaults_to_rmatrix() {
    assert_eq!(parse(&["--", "codex"]).unwrap().shellsaver, "rmatrix");
}

#[test]
fn file_without_choice_uses_the_default() {
    let home = tempfile::tempdir().unwrap();
    write_config(home.path(), "minutes = 5\n");
    let config = parse_with_home(&["--", "codex"], &[], home.path()).unwrap();
    assert_eq!(config.shellsaver, "rmatrix");
}

#[test]
fn file_choice_applies_without_flag_or_variable() {
    let home = tempfile::tempdir().unwrap();
    write_config(home.path(), "shellsaver = \"cmatrix\"\n");
    let config = parse_with_home(&["--", "codex"], &[], home.path()).unwrap();
    assert_eq!(config.shellsaver, "cmatrix");
}

#[test]
fn variable_beats_file() {
    let home = tempfile::tempdir().unwrap();
    write_config(home.path(), "shellsaver = \"cmatrix\"\n");
    let config = parse_with_home(
        &["--", "codex"],
        &[("PISOLINO_SHELLSAVER", "static")],
        home.path(),
    )
    .unwrap();
    assert_eq!(config.shellsaver, "static");
}

#[test]
fn flag_beats_variable_and_file() {
    let home = tempfile::tempdir().unwrap();
    write_config(home.path(), "shellsaver = \"hermit\"\n");
    let config = parse_with_home(
        &["--shellsaver", "aquarium", "--", "codex"],
        &[("PISOLINO_SHELLSAVER", "cmatrix")],
        home.path(),
    )
    .unwrap();
    assert_eq!(config.shellsaver, "aquarium");
}

#[test]
fn flag_and_variable_ignore_an_invalid_file_shellsaver() {
    let home = tempfile::tempdir().unwrap();
    write_config(home.path(), "shellsaver = \"nope\"\n");
    let config =
        parse_with_home(&["--shellsaver", "static", "--", "codex"], &[], home.path()).unwrap();
    assert_eq!(config.shellsaver, "static");
    let config = parse_with_home(
        &["--", "codex"],
        &[("PISOLINO_SHELLSAVER", "static")],
        home.path(),
    )
    .unwrap();
    assert_eq!(config.shellsaver, "static");
}

#[test]
fn malformed_file_fails_even_when_a_flag_or_variable_picks_the_shellsaver() {
    let home = tempfile::tempdir().unwrap();
    let path = write_config(home.path(), "shellsaver = [\n");
    let error = parse_with_home(&["--shellsaver", "static", "--", "codex"], &[], home.path())
        .unwrap_err()
        .to_string();
    assert!(
        error.starts_with(&format!("{}: ", path.display())),
        "{error}"
    );
    let error = parse_with_home(
        &["--", "codex"],
        &[("PISOLINO_SHELLSAVER", "static")],
        home.path(),
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.starts_with(&format!("{}: ", path.display())),
        "{error}"
    );
}

#[test]
fn pause_when_unfocused_defaults_to_true() {
    assert!(parse(&["--", "codex"]).unwrap().pause_when_unfocused);
    let home = tempfile::tempdir().unwrap();
    write_config(home.path(), "minutes = 5\n");
    assert!(
        parse_with_home(&["--", "codex"], &[], home.path())
            .unwrap()
            .pause_when_unfocused
    );
}

#[test]
fn pause_when_unfocused_reads_either_boolean() {
    for (text, expected) in [
        ("pause_when_unfocused = true\n", true),
        ("pause_when_unfocused = false\n", false),
    ] {
        let home = tempfile::tempdir().unwrap();
        write_config(home.path(), text);
        let config = parse_with_home(&["--", "codex"], &[], home.path()).unwrap();
        assert_eq!(config.pause_when_unfocused, expected, "{text}");
    }
}

#[test]
fn non_boolean_pause_values_name_the_file() {
    let home = tempfile::tempdir().unwrap();
    for text in [
        "pause_when_unfocused = \"false\"\n",
        "pause_when_unfocused = 0\n",
    ] {
        write_config(home.path(), text);
        let error = parse_with_home(&["--", "codex"], &[], home.path())
            .unwrap_err()
            .to_string();
        assert_eq!(
            error,
            format!(
                "{}: pause_when_unfocused must be true or false",
                home.path().join(CONFIG_FILE).display()
            ),
            "{text}"
        );
    }
}

#[test]
fn pause_when_unfocused_reads_the_file_for_preview() {
    let home = tempfile::tempdir().unwrap();
    write_config(home.path(), "pause_when_unfocused = false\n");
    let env = |name: &str| (name == "HOME").then(|| home.path().as_os_str().to_owned());
    assert!(!pause_when_unfocused(&env).unwrap());
    assert!(pause_when_unfocused(&|_| None).unwrap());
    write_config(home.path(), "pause_when_unfocused = \"false\"\n");
    assert_eq!(
        pause_when_unfocused(&env).unwrap_err().to_string(),
        format!(
            "{}: pause_when_unfocused must be true or false",
            home.path().join(CONFIG_FILE).display()
        )
    );
}

#[test]
fn argument_errors_precede_config_file_errors() {
    let home = tempfile::tempdir().unwrap();
    write_config(home.path(), "shellsaver = [\n");
    assert_eq!(
        parse_with_home(&["--"], &[], home.path())
            .unwrap_err()
            .to_string(),
        "expected -- AGENT [OPTIONS]"
    );
    assert_eq!(
        parse_with_home(&["--minutes", "x", "--", "codex"], &[], home.path())
            .unwrap_err()
            .to_string(),
        "invalid float literal"
    );
}

#[test]
fn file_shellsaver_and_pause_setting_apply_together() {
    let home = tempfile::tempdir().unwrap();
    write_config(
        home.path(),
        "shellsaver = \"cmatrix\"\npause_when_unfocused = false\n",
    );
    let config = parse_with_home(&["--", "codex"], &[], home.path()).unwrap();
    assert_eq!(config.shellsaver, "cmatrix");
    assert!(!config.pause_when_unfocused);
}

#[test]
fn missing_file_uses_default() {
    let home = tempfile::tempdir().unwrap();
    let config = parse_with_home(&["--", "codex"], &[], home.path()).unwrap();
    assert_eq!(config.shellsaver, "rmatrix");
}

#[test]
fn empty_file_uses_default() {
    let home = tempfile::tempdir().unwrap();
    write_config(home.path(), " \n");
    let config = parse_with_home(&["--", "codex"], &[], home.path()).unwrap();
    assert_eq!(config.shellsaver, "rmatrix");
}

#[test]
fn invalid_file_value_names_the_file() {
    let home = tempfile::tempdir().unwrap();
    let path = write_config(home.path(), "shellsaver = \"nope\"\n");
    let error = parse_with_home(&["--", "codex"], &[], home.path())
        .unwrap_err()
        .to_string();
    assert_eq!(error, format!("{}: unknown shellsaver", path.display()));
}

#[test]
fn xdg_config_home_is_not_read() {
    let home = tempfile::tempdir().unwrap();
    let xdg = tempfile::tempdir().unwrap();
    let path = xdg.path().join("pisolino/config.toml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "shellsaver = \"cmatrix\"\n").unwrap();
    assert!(path.is_file());
    let config = parse_with_home(
        &["--", "codex"],
        &[("XDG_CONFIG_HOME", xdg.path().to_str().unwrap())],
        home.path(),
    )
    .unwrap();
    assert_eq!(config.shellsaver, "rmatrix");
}

#[test]
fn missing_home_uses_default() {
    let config = Config::parse_with(vec!["--".into(), "codex".into()], |_| None).unwrap();
    assert_eq!(config.shellsaver, "rmatrix");
    assert!(config.pause_when_unfocused);
}

#[test]
fn empty_home_is_unset() {
    let empty = |name: &str| (name == "HOME").then(|| OsString::from(""));
    assert_eq!(config_path(&empty), None);
}

#[test]
fn non_string_file_value_names_the_file() {
    let home = tempfile::tempdir().unwrap();
    let path = write_config(home.path(), "shellsaver = 1\n");
    let error = parse_with_home(&["--", "codex"], &[], home.path())
        .unwrap_err()
        .to_string();
    assert_eq!(error, format!("{}: unknown shellsaver", path.display()));
}

#[test]
fn malformed_file_names_the_file() {
    let home = tempfile::tempdir().unwrap();
    let path = write_config(home.path(), "shellsaver = [\n");
    let error = parse_with_home(&["--", "codex"], &[], home.path())
        .unwrap_err()
        .to_string();
    assert!(
        error.starts_with(&format!("{}: ", path.display())),
        "{error}"
    );
}

#[test]
fn shellsaver_accepts_every_builtin_name() {
    for name in ["static", "aquarium", "logo", "hermit", "party", "cmatrix"] {
        assert_eq!(
            parse(&["--shellsaver", name, "--", "codex"])
                .unwrap()
                .shellsaver,
            name
        );
    }
}

#[test]
fn shellsaver_flag_beats_variable() {
    let config = parse_with(
        &["--shellsaver", "static", "--", "codex"],
        &[("PISOLINO_SHELLSAVER", "cmatrix")],
    )
    .unwrap();
    assert_eq!(config.shellsaver, "static");
}

#[test]
fn unknown_shellsaver_names_the_variable() {
    assert_eq!(
        parse_with(&["--", "codex"], &[("PISOLINO_SHELLSAVER", "nope")])
            .unwrap_err()
            .to_string(),
        "PISOLINO_SHELLSAVER: unknown shellsaver"
    );
    assert_eq!(
        parse(&["--shellsaver", "nope", "--", "codex"])
            .unwrap_err()
            .to_string(),
        "unknown shellsaver"
    );
}

#[test]
fn boolean_shellsaver_values_are_rejected() {
    for value in ["true", "false"] {
        assert_eq!(
            parse_with(&["--", "codex"], &[("PISOLINO_SHELLSAVER", value)])
                .unwrap_err()
                .to_string(),
            "PISOLINO_SHELLSAVER: unknown shellsaver",
            "{value}"
        );
        assert_eq!(
            parse(&["--shellsaver", value, "--", "codex"])
                .unwrap_err()
                .to_string(),
            "unknown shellsaver",
            "{value}"
        );
    }
}

#[test]
fn scene_flag_is_unknown() {
    assert_eq!(
        parse(&["--scene", "aquarium", "--", "codex"])
            .unwrap_err()
            .to_string(),
        "unknown option: --scene"
    );
}

#[test]
fn defaults_apply_without_flags_or_environment() {
    let config = parse(&["--", "codex"]).unwrap();
    assert_eq!(config.timeout, Duration::from_secs(15 * 60));
    assert_eq!(config.shellsaver, "rmatrix");
    assert!(config.pause_when_unfocused);
    assert_eq!(config.zsh_root, None);
}

#[test]
fn environment_settings_apply_without_flags() {
    let config = parse_with(
        &["--", "codex"],
        &[
            ("PISOLINO_MINUTES", "2.5"),
            ("PISOLINO_SHELLSAVER", "cmatrix"),
            ("PISOLINO_SHELLSAVER_ROOT", "/tmp/zsh root"),
        ],
    )
    .unwrap();
    assert_eq!(config.timeout, Duration::from_secs(150));
    assert_eq!(config.shellsaver, "cmatrix");
    assert_eq!(config.zsh_root, Some("/tmp/zsh root".into()));
}

#[test]
fn flags_win_over_environment_per_setting() {
    let environment = [
        ("PISOLINO_MINUTES", "5"),
        ("PISOLINO_SHELLSAVER", "cmatrix"),
        ("PISOLINO_SHELLSAVER_ROOT", "/env/zsh"),
        ("ZSH", "/zsh"),
    ];

    let config = parse_with(&["--minutes", "2", "--", "codex"], &environment).unwrap();
    assert_eq!(config.timeout, Duration::from_secs(120));
    assert_eq!(config.shellsaver, "cmatrix");
    assert_eq!(config.zsh_root, Some("/env/zsh".into()));

    let config = parse_with(&["--shellsaver", "aquarium", "--", "codex"], &environment).unwrap();
    assert_eq!(config.timeout, Duration::from_secs(300));
    assert_eq!(config.shellsaver, "aquarium");
    assert_eq!(config.zsh_root, Some("/env/zsh".into()));

    let config = parse_with(&["--zsh-root", "/flag/zsh", "--", "codex"], &environment).unwrap();
    assert_eq!(config.timeout, Duration::from_secs(300));
    assert_eq!(config.shellsaver, "cmatrix");
    assert_eq!(config.zsh_root, Some("/flag/zsh".into()));
}

#[test]
fn environment_values_fail_with_their_variable_name() {
    fn error(args: &[&str], environment: &[(&str, &str)]) -> String {
        parse_with(args, environment).unwrap_err().to_string()
    }
    for value in ["-1", "NaN", "inf", "1e300", "no"] {
        assert_eq!(
            error(&["--", "codex"], &[("PISOLINO_MINUTES", value)]),
            format!(
                "PISOLINO_MINUTES: {}",
                error(&["--minutes", value, "--", "codex"], &[])
            ),
            "{value}"
        );
    }
    assert_eq!(
        error(&["--", "codex"], &[("PISOLINO_SHELLSAVER", "nope")]),
        format!(
            "PISOLINO_SHELLSAVER: {}",
            error(&["--shellsaver", "nope", "--", "codex"], &[])
        )
    );
}

#[test]
fn ignored_environment_values_are_not_validated() {
    let config = parse_with(
        &[
            "--minutes",
            "2",
            "--shellsaver",
            "aquarium",
            "--zsh-root",
            "/flag/zsh",
            "--",
            "codex",
        ],
        &[
            ("PISOLINO_MINUTES", "nope"),
            ("PISOLINO_SHELLSAVER", "nope"),
            ("PISOLINO_SCENE", "nope"),
            ("PISOLINO_SHELLSAVER_ROOT", "/env/zsh"),
            ("ZSH", "/zsh"),
        ],
    )
    .unwrap();
    assert_eq!(config.timeout, Duration::from_secs(120));
    assert_eq!(config.shellsaver, "aquarium");
    assert_eq!(config.zsh_root, Some("/flag/zsh".into()));
}

#[test]
fn empty_environment_values_count_as_unset() {
    let config = parse_with(
        &["--", "codex"],
        &[
            ("PISOLINO_MINUTES", ""),
            ("PISOLINO_SHELLSAVER", ""),
            ("PISOLINO_SHELLSAVER_ROOT", ""),
        ],
    )
    .unwrap();
    assert_eq!(config.timeout, Duration::from_secs(15 * 60));
    assert_eq!(config.shellsaver, "rmatrix");
    assert_eq!(config.zsh_root, None);
}

#[test]
fn shellsaver_root_falls_back_to_zsh() {
    let config = parse_with(&["--", "codex"], &[("ZSH", "/zsh")]).unwrap();
    assert_eq!(config.zsh_root, Some("/zsh".into()));

    let config = parse_with(
        &["--", "codex"],
        &[("PISOLINO_SHELLSAVER_ROOT", "/root"), ("ZSH", "/zsh")],
    )
    .unwrap();
    assert_eq!(config.zsh_root, Some("/root".into()));

    let config = parse_with(
        &["--", "codex"],
        &[("PISOLINO_SHELLSAVER_ROOT", ""), ("ZSH", "/zsh")],
    )
    .unwrap();
    assert_eq!(config.zsh_root, Some("/zsh".into()));

    let config = parse_with(&["--", "codex"], &[("ZSH", "")]).unwrap();
    assert_eq!(config.zsh_root, None);
}

#[cfg(unix)]
#[test]
fn non_utf8_values_match_between_flags_and_environment() {
    use std::os::unix::ffi::OsStringExt;

    let invalid = || OsString::from_vec(vec![0xff]);
    let environment_error = Config::parse_with(vec!["--".into(), "codex".into()], |name| {
        (name == "PISOLINO_MINUTES").then(invalid)
    })
    .unwrap_err()
    .to_string();
    let flag_error = Config::parse_with(
        vec!["--minutes".into(), invalid(), "--".into(), "codex".into()],
        |_| None,
    )
    .unwrap_err()
    .to_string();
    assert_eq!(environment_error, format!("PISOLINO_MINUTES: {flag_error}"));

    let environment_error = Config::parse_with(vec!["--".into(), "codex".into()], |name| {
        (name == "PISOLINO_SHELLSAVER").then(invalid)
    })
    .unwrap_err()
    .to_string();
    let flag_error = Config::parse_with(
        vec![
            "--shellsaver".into(),
            invalid(),
            "--".into(),
            "codex".into(),
        ],
        |_| None,
    )
    .unwrap_err()
    .to_string();
    assert_eq!(
        environment_error,
        format!("PISOLINO_SHELLSAVER: {flag_error}")
    );
}
