use super::*;
use crate::Result;
use std::time::Duration;

fn parse_with(args: &[&str], environment: &[(&str, &str)]) -> Result<Config> {
    Config::parse_with(args.iter().map(Into::into).collect(), |name| {
        environment
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).into())
    })
}

fn parse(args: &[&str]) -> Result<Config> {
    parse_with(args, &[])
}

fn parse_minutes(minutes: &str) -> Result<Config> {
    parse(&["--minutes", minutes, "--", "codex"])
}

fn shellsaver(value: &str) -> bool {
    parse(&["--shellsaver", value, "--", "codex"])
        .unwrap()
        .shellsaver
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
fn shellsaver_defaults_true_and_falsy_values_disable() {
    assert!(parse(&["--", "codex"]).unwrap().shellsaver);
    for value in ["true", "yes", "1", "anything-else"] {
        assert!(shellsaver(value), "{value}");
    }
    for value in ["no", "No", "false", "FALSE", "0"] {
        assert!(!shellsaver(value), "{value}");
    }
}

#[test]
fn defaults_apply_without_flags_or_environment() {
    let config = parse(&["--", "codex"]).unwrap();
    assert_eq!(config.timeout, Duration::from_secs(15 * 60));
    assert!(config.shellsaver);
    assert_eq!(config.scene, "aquarium");
    assert_eq!(config.zsh_root, None);
}

#[test]
fn environment_settings_apply_without_flags() {
    let config = parse_with(
        &["--", "codex"],
        &[
            ("PISOLINO_MINUTES", "2.5"),
            ("PISOLINO_SHELLSAVER", "false"),
            ("PISOLINO_SCENE", "logo"),
            ("PISOLINO_SHELLSAVER_ROOT", "/tmp/zsh root"),
        ],
    )
    .unwrap();
    assert_eq!(config.timeout, Duration::from_secs(150));
    assert!(!config.shellsaver);
    assert_eq!(config.scene, "logo");
    assert_eq!(config.zsh_root, Some("/tmp/zsh root".into()));
}

#[test]
fn flags_win_over_environment_per_setting() {
    let environment = [
        ("PISOLINO_MINUTES", "5"),
        ("PISOLINO_SHELLSAVER", "false"),
        ("PISOLINO_SCENE", "logo"),
        ("PISOLINO_SHELLSAVER_ROOT", "/env/zsh"),
        ("ZSH", "/zsh"),
    ];

    let config = parse_with(&["--minutes", "2", "--", "codex"], &environment).unwrap();
    assert_eq!(config.timeout, Duration::from_secs(120));
    assert!(!config.shellsaver);
    assert_eq!(config.scene, "logo");
    assert_eq!(config.zsh_root, Some("/env/zsh".into()));

    let config = parse_with(&["--shellsaver", "true", "--", "codex"], &environment).unwrap();
    assert_eq!(config.timeout, Duration::from_secs(300));
    assert!(config.shellsaver);
    assert_eq!(config.scene, "logo");
    assert_eq!(config.zsh_root, Some("/env/zsh".into()));

    let config = parse_with(&["--scene", "party", "--", "codex"], &environment).unwrap();
    assert_eq!(config.timeout, Duration::from_secs(300));
    assert!(!config.shellsaver);
    assert_eq!(config.scene, "party");
    assert_eq!(config.zsh_root, Some("/env/zsh".into()));

    let config = parse_with(&["--zsh-root", "/flag/zsh", "--", "codex"], &environment).unwrap();
    assert_eq!(config.timeout, Duration::from_secs(300));
    assert!(!config.shellsaver);
    assert_eq!(config.scene, "logo");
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
        error(&["--", "codex"], &[("PISOLINO_SCENE", "nope")]),
        format!(
            "PISOLINO_SCENE: {}",
            error(&["--scene", "nope", "--", "codex"], &[])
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
            "true",
            "--scene",
            "party",
            "--zsh-root",
            "/flag/zsh",
            "--",
            "codex",
        ],
        &[
            ("PISOLINO_MINUTES", "nope"),
            ("PISOLINO_SCENE", "nope"),
            ("PISOLINO_SHELLSAVER", "no"),
            ("PISOLINO_SHELLSAVER_ROOT", "/env/zsh"),
            ("ZSH", "/zsh"),
        ],
    )
    .unwrap();
    assert_eq!(config.timeout, Duration::from_secs(120));
    assert!(config.shellsaver);
    assert_eq!(config.scene, "party");
    assert_eq!(config.zsh_root, Some("/flag/zsh".into()));
}

#[test]
fn empty_environment_values_count_as_unset() {
    let config = parse_with(
        &["--", "codex"],
        &[
            ("PISOLINO_MINUTES", ""),
            ("PISOLINO_SHELLSAVER", ""),
            ("PISOLINO_SCENE", ""),
            ("PISOLINO_SHELLSAVER_ROOT", ""),
        ],
    )
    .unwrap();
    assert_eq!(config.timeout, Duration::from_secs(15 * 60));
    assert!(config.shellsaver);
    assert_eq!(config.scene, "aquarium");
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
        (name == "PISOLINO_SCENE").then(invalid)
    })
    .unwrap_err()
    .to_string();
    let flag_error = Config::parse_with(
        vec!["--scene".into(), invalid(), "--".into(), "codex".into()],
        |_| None,
    )
    .unwrap_err()
    .to_string();
    assert_eq!(environment_error, format!("PISOLINO_SCENE: {flag_error}"));

    let config = Config::parse_with(vec!["--".into(), "codex".into()], |name| {
        (name == "PISOLINO_SHELLSAVER").then(invalid)
    })
    .unwrap();
    assert!(config.shellsaver);
}
