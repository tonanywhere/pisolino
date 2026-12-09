use super::*;
use std::{ffi::OsString, os::unix::ffi::OsStringExt};

fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(|value| OsString::from(*value)).collect()
}

fn parse(values: &[&str], stdin_is_tty: bool) -> Launch {
    Launch::parse(&args(values), stdin_is_tty, false).unwrap()
}

#[test]
fn invocations_that_are_not_the_interactive_tui_are_unsupervised() {
    for values in [
        vec!["run", "hi"],
        vec!["serve"],
        vec!["auth", "login"],
        vec!["--help"],
        vec!["-v"],
        vec!["--pure"],
        vec!["--bogus"],
        vec!["-z"],
        vec!["--agent", "--help"],
        vec!["--model", "-v"],
        vec!["--model", "--pure"],
        vec!["--yolo", "false", "run", "hi"],
        vec!["--wizard"],
        vec!["--completions", "bash"],
        vec!["--server", "http://127.0.0.1:4096"],
        vec!["login"],
        vec!["update"],
        vec!["pair"],
        vec!["machine"],
        vec!["reload"],
        vec!["stats"],
        vec!["mini"],
        vec!["plugin"],
        vec!["session"],
        vec!["api"],
        vec!["acp"],
        vec!["debug"],
        vec!["mcp"],
        vec!["models"],
        vec!["upgrade"],
        vec!["uninstall"],
        vec!["service"],
        vec!["--server=http://127.0.0.1:4096"],
        vec!["--completions=bash"],
    ] {
        assert!(parse(&values, true).unsupervised, "{values:?}");
    }
    for values in [
        vec![],
        vec!["--model", "a/b", "--agent", "build"],
        vec!["--model=a/b"],
        vec!["../proj"],
        vec!["-c", "-s", "ses_1", "--fork", "--prompt", "fix it"],
        vec!["--cors", "a", "--cors", "b"],
        vec!["--", "--help"],
    ] {
        assert!(!parse(&values, true).unsupervised, "{values:?}");
    }
}

#[test]
fn non_tty_stdin_or_a_blocked_reporter_is_unsupervised() {
    assert!(parse(&[], false).unsupervised);
    assert!(
        Launch::parse(&args(&[]), true, true).unwrap().unsupervised,
        "a user OPENCODE_TUI_CONFIG or OPENCODE_PURE blocks the reporter"
    );
}

#[test]
fn replayed_options_keep_their_original_token_form() {
    for (values, replayed_options) in [
        (vec![], vec![]),
        (
            vec!["--model", "a/b", "--agent", "build"],
            vec!["--model", "a/b", "--agent", "build"],
        ),
        (vec!["--model=a/b"], vec!["--model=a/b"]),
        (vec!["../proj"], vec![]),
        (
            vec!["-c", "-s", "ses_1", "--fork", "--prompt", "fix it"],
            vec![],
        ),
        (
            vec!["--cors", "a", "--cors", "b"],
            vec!["--cors", "a", "--cors", "b"],
        ),
        (vec!["--", "--help"], vec![]),
        (vec!["--model", "--fork"], vec!["--model"]),
        (vec!["--agent", "--yolo"], vec!["--agent", "--yolo"]),
        (vec!["--yolo", "false"], vec!["--yolo", "false"]),
        (
            vec!["--dangerously-skip-permissions", "false"],
            vec!["--dangerously-skip-permissions", "false"],
        ),
        (
            vec!["--session=ses_1", "--prompt=x", "--fork", "--model=a/b"],
            vec!["--model=a/b"],
        ),
        (vec!["-p", "hi"], vec![]),
        (vec!["--auto", "false"], vec!["--auto", "false"]),
        (vec!["--standalone=true"], vec!["--standalone=true"]),
        (
            vec!["--model", "a/b", "--", "--agent", "ignored"],
            vec!["--model", "a/b"],
        ),
    ] {
        let launch = parse(&values, true);
        assert!(!launch.unsupervised, "{values:?}");
        assert_eq!(
            launch.replayed_options,
            args(&replayed_options),
            "{values:?}"
        );
        assert_eq!(launch.initial, args(&values), "{values:?}");
    }
}

#[test]
fn v2_flag_standalone_supervised() {
    let launch = parse(&["--standalone"], true);
    assert!(!launch.unsupervised);
    assert_eq!(launch.replayed_options, args(&["--standalone"]));
    assert!(replay_supported(&launch.replayed_options, 2));
}

#[test]
fn v1_flag_model_supervised() {
    let launch = parse(&["--model", "a/b"], true);
    assert!(!launch.unsupervised);
    assert_eq!(launch.replayed_options, args(&["--model", "a/b"]));
    assert!(replay_supported(&launch.replayed_options, 1));
}

#[test]
fn v2_log_level_choices_gate_replay() {
    for values in [
        vec!["--log-level", "debug"],
        vec!["--log-level", "warning"],
        vec!["--log-level=debug"],
    ] {
        let launch = parse(&values, true);
        assert!(
            replay_supported(&launch.replayed_options, 2),
            "{values:?} must stay replayable"
        );
    }
    for values in [
        vec!["--log-level", "DEBUG"],
        vec!["--log-level=DEBUG"],
        vec!["--log-level"],
    ] {
        let launch = parse(&values, true);
        assert!(
            !replay_supported(&launch.replayed_options, 2),
            "{values:?} must block hibernation"
        );
    }
    let non_utf8 = Launch::parse(
        &[
            OsString::from("--log-level"),
            OsString::from_vec(vec![0xff]),
        ],
        true,
        false,
    )
    .unwrap();
    assert!(!non_utf8.unsupervised);
    assert!(!replay_supported(&non_utf8.replayed_options, 2));
}

#[test]
fn replay_support_crosses_majors() {
    for (values, major, supported) in [
        (vec![], 1, true),
        (vec![], 2, true),
        (vec![], 3, false),
        (vec!["--standalone"], 1, false),
        (vec!["--model", "x"], 2, false),
        (vec!["--model=x"], 2, false),
        (vec!["--mini"], 2, false),
        (vec!["--port", "4096"], 2, false),
        (vec!["--standalone=true"], 2, true),
        (vec![], 0, false),
    ] {
        let launch = parse(&values, true);
        assert_eq!(
            replay_supported(&launch.replayed_options, major),
            supported,
            "{values:?} at major {major}"
        );
    }
}

#[test]
fn v1_replay_unchanged() {
    for values in [
        vec!["--model", "a/b", "--agent", "build"],
        vec!["--cors", "a", "--cors", "b"],
        vec!["--log-level", "DEBUG"],
        vec!["--mini", "--demo"],
        vec!["--port", "4096"],
    ] {
        let launch = parse(&values, true);
        assert!(
            replay_supported(&launch.replayed_options, 1),
            "{values:?} must stay replayable for major 1"
        );
    }
}

#[test]
fn a_value_option_keeps_its_following_token_out_of_classification() {
    let launch = parse(&["--agent", "run", "hi"], true);
    assert!(!launch.unsupervised);
    assert_eq!(launch.replayed_options, args(&["--agent", "run"]));
}

#[test]
fn launch_token_is_32_random_bytes_as_hex() {
    let first = launch_token().unwrap();
    let second = launch_token().unwrap();
    assert_eq!(first.len(), 64);
    assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_ne!(first, second);
}
