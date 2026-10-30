use crate::config::*;
use crate::Result;
use std::time::Duration;

fn parse(minutes: &str) -> Result<Config> {
    Config::parse(
        ["--minutes", minutes, "--", "codex"]
            .map(Into::into)
            .to_vec(),
    )
}
fn shellsaver(value: &str) -> bool {
    Config::parse(
        ["--shellsaver", value, "--", "codex"]
            .map(Into::into)
            .to_vec(),
    )
    .unwrap()
    .shellsaver
}
#[test]
fn unrecognized_supervisor_words_report_command_or_option() {
    fn error(args: &[&str]) -> String {
        Config::parse(args.iter().map(Into::into).collect())
            .unwrap_err()
            .to_string()
    }
    assert_eq!(error(&["frobnicate"]), "unknown command: frobnicate");
    assert_eq!(error(&["--bogus", "value"]), "unknown option: --bogus");
    assert_eq!(error(&["--minutes"]), "missing option value");
}

#[test]
fn timers_are_finite_nonnegative_durations() {
    assert_eq!(parse("0").unwrap().timeout, Duration::ZERO);
    assert_eq!(parse("0.1").unwrap().timeout, Duration::from_secs(6));
    for value in ["-1", "NaN", "inf", "1e300", "no"] {
        assert!(parse(value).is_err());
    }
}
#[test]
fn arguments_remain_literal() {
    let config = Config::parse(
        ["--", "codex", "-C", "/tmp/a b;$(false)"]
            .map(Into::into)
            .to_vec(),
    )
    .unwrap();
    assert_eq!(config.args[1], "/tmp/a b;$(false)");
}
#[test]
fn shellsaver_defaults_true_and_falsy_values_disable() {
    assert!(
        Config::parse(["--", "codex"].map(Into::into).to_vec())
            .unwrap()
            .shellsaver
    );
    for value in ["true", "yes", "1", "anything-else"] {
        assert!(shellsaver(value), "{value}");
    }
    for value in ["no", "No", "false", "FALSE", "0"] {
        assert!(!shellsaver(value), "{value}");
    }
}
