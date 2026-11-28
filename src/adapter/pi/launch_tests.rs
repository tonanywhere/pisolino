use super::*;
use crate::adapter::pi::tests::args;

#[test]
fn pi_noninteractive_modes_and_management_commands_are_unsupervised() {
    for values in [
        vec!["-p", "hi"],
        vec!["--mode", "rpc"],
        vec!["--help"],
        vec!["-v"],
        vec!["auth", "login"],
        vec!["--no-session"],
    ] {
        assert!(
            Launch::parse(&args(&values), true).unwrap().unsupervised,
            "{values:?}"
        );
    }
    assert!(
        Launch::parse(&args(&["anything"]), false)
            .unwrap()
            .unsupervised
    );
}

#[test]
fn pi_interactive_launches_are_supervised() {
    for values in [
        vec![],
        vec!["--model", "sonnet", "fix it"],
        vec!["--", "--help"],
        vec!["@img.png", "hi"],
        vec!["--model", "sonnet", "list"],
        vec!["--verbose", "install"],
        vec!["--no-themes", "config"],
        vec!["--export"],
    ] {
        assert!(
            !Launch::parse(&args(&values), true).unwrap().unsupervised,
            "{values:?}"
        );
    }
}

#[test]
fn pi_replayed_options_drop_prompts_attachments_and_selectors() {
    for (values, replayed_options) in [
        (vec![], vec![]),
        (
            vec!["--model", "sonnet", "fix it"],
            vec!["--model", "sonnet"],
        ),
        (
            vec!["--continue", "--session", "x", "--fork", "y", "--name", "n"],
            vec![],
        ),
        (vec!["--preset=fast"], vec!["--preset=fast"]),
        (vec!["@img.png", "hi"], vec![]),
    ] {
        let launch = Launch::parse(&args(&values), true).unwrap();
        assert_eq!(
            launch.replayed_options,
            args(&replayed_options),
            "{values:?}"
        );
    }
}

#[test]
fn pi_inline_selector_spelling_is_an_extension_flag() {
    let launch = Launch::parse(&args(&["--session=/p"]), true).unwrap();
    assert!(launch.replayable);
    assert_eq!(launch.replayed_options, args(&["--session=/p"]));
}

#[test]
fn pi_ambiguous_extension_flags_disable_hibernation() {
    let boolean_flag = Launch::parse(&args(&["--preset", "fast", "hi"]), true).unwrap();
    assert!(!boolean_flag.replayable);
    assert!(boolean_flag.replayed_options.is_empty());

    let inline_flag = Launch::parse(&args(&["--preset=fast"]), true).unwrap();
    assert!(inline_flag.replayable);

    let unknown_short = Launch::parse(&args(&["-zz"]), true).unwrap();
    assert!(!unknown_short.replayable);
}

#[test]
fn pi_extension_injection_keeps_the_option_boundary() {
    let launch = Launch::parse(
        &args(&["--extension", "/tmp/user.ts", "--", "--flaglike"]),
        true,
    )
    .unwrap();
    assert_eq!(
        launch.inject_reporter(&launch.initial, OsStr::new("/tmp/owned.ts")),
        args(&[
            "--extension",
            "/tmp/user.ts",
            "--extension",
            "/tmp/owned.ts",
            "--",
            "--flaglike",
        ])
    );

    let bare = Launch::parse(&args(&["prompt"]), true).unwrap();
    assert_eq!(
        bare.inject_reporter(&bare.initial, OsStr::new("/tmp/owned.ts")),
        args(&["prompt", "--extension", "/tmp/owned.ts"])
    );
}

#[test]
fn pi_extension_injection_does_not_become_an_option_value() {
    let missing_value = Launch::parse(&args(&["--model"]), true).unwrap();
    assert_eq!(
        missing_value.inject_reporter(&missing_value.initial, OsStr::new("/tmp/owned.ts")),
        args(&["--extension", "/tmp/owned.ts", "--model"])
    );

    let separator_value = Launch::parse(&args(&["--system-prompt", "--", "foo"]), true).unwrap();
    assert_eq!(
        separator_value.inject_reporter(&separator_value.initial, OsStr::new("/tmp/owned.ts")),
        args(&[
            "--system-prompt",
            "--",
            "foo",
            "--extension",
            "/tmp/owned.ts",
        ])
    );
}
