use super::*;
use crate::adapter::claude::tests::args;

#[test]
fn direct_commands_pass_through_while_option_values_stay_supervised() {
    for values in [
        vec!["-p", "x"],
        vec!["--version"],
        vec!["mcp", "list"],
        vec!["agents"],
        vec!["--model", "sonnet", "agents"],
    ] {
        assert!(
            Launch::parse(&args(&values), true).unwrap().passthrough,
            "{values:?}"
        );
    }
    for values in [
        vec!["--model", "agents"],
        vec!["fix", "agents"],
        vec!["--model", "sonnet"],
        vec!["--add-dir", "a", "mcp"],
    ] {
        assert!(
            !Launch::parse(&args(&values), true).unwrap().passthrough,
            "{values:?}"
        );
    }
    assert!(
        Launch::parse(&args(&["--model", "sonnet"]), false)
            .unwrap()
            .passthrough
    );
}

#[test]
fn resume_replays_only_persistent_options() {
    let launch = Launch::parse(
        &args(&[
            "--model",
            "sonnet",
            "--resume",
            "abc",
            "-c",
            "prompt",
            "--add-dir",
            "a",
            "b",
        ]),
        true,
    )
    .unwrap();
    assert_eq!(
        launch.persistent,
        args(&["--model", "sonnet", "--add-dir", "a", "b"])
    );
    assert!(launch.replayable);
    assert!(!launch.has_settings);
}

#[test]
fn channel_options_consume_every_server() {
    let launch = Launch::parse(
        &args(&["--channels", "server:a", "server:b", "agents"]),
        true,
    )
    .unwrap();
    assert!(!launch.passthrough);
    assert!(!launch.replayable);
    assert_eq!(
        launch.persistent,
        args(&["--channels", "server:a", "server:b", "agents"])
    );
}

#[test]
fn inline_variadic_options_never_swallow_the_prompt() {
    let inline = Launch::parse(&args(&["--allowed-tools=Bash", "fix the bug"]), true).unwrap();
    assert_eq!(inline.persistent, args(&["--allowed-tools=Bash"]));
    assert!(inline.replayable);

    // Without an inline value the option owns every following token.
    let separate = Launch::parse(&args(&["--add-dir", "/x", "fix the bug"]), true).unwrap();
    assert_eq!(
        separate.persistent,
        args(&["--add-dir", "/x", "fix the bug"])
    );
}

#[test]
fn ambiguous_or_unreproducible_options_disable_hibernation() {
    for values in [
        vec!["-w", "x"],
        vec!["--worktree", "x"],
        vec!["--environment", "ccpool_x"],
        vec!["--environment=ccpool_x"],
        vec!["--rc"],
        vec!["--remote-control"],
        vec!["--dangerously-load-development-channels", "server:x"],
        vec!["--flag", "value"],
        vec!["-z"],
    ] {
        assert!(
            !Launch::parse(&args(&values), true).unwrap().replayable,
            "{values:?}"
        );
    }
    assert!(Launch::parse(&args(&["--flag"]), true).unwrap().replayable);
}

#[test]
fn separator_stops_parsing_and_settings_are_detected_in_both_forms() {
    let launch = Launch::parse(&args(&["--model", "sonnet", "--", "--resume", "x"]), true).unwrap();
    assert_eq!(launch.persistent, args(&["--model", "sonnet"]));
    assert!(launch.replayable);
    assert!(!launch.has_settings);

    assert!(
        Launch::parse(&args(&["--settings=x"]), true)
            .unwrap()
            .has_settings
    );
    assert!(
        Launch::parse(&args(&["--settings", "x"]), true)
            .unwrap()
            .has_settings
    );
}
