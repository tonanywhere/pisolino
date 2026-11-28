use super::*;
use std::ffi::OsString;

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
