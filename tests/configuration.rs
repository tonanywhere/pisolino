use pisolino::{adapter, adapter::codex::Launch, config::Config};

#[test]
fn unsafe_or_ambiguous_launch_forms_fail_before_terminal_allocation() {
    for args in [
        vec!["--no-daemon"],
        vec!["--remote"],
        vec!["-c", "model=x"],
        vec!["-p", "custom"],
        vec!["--add-dir", "/tmp"],
        vec!["--worktree"],
        vec!["--last"],
        vec!["-m"],
        vec!["resume", "--last"],
    ] {
        assert!(Launch::parse(&args.into_iter().map(Into::into).collect::<Vec<_>>()).is_err());
    }
}

#[test]
fn codex_disconnect_resume_command_parses_and_strips_the_stale_remote() {
    let args = [
        "--remote",
        "unix:///tmp/pisolino-x/rpc.sock",
        "resume",
        "01a13793-4b7a-7092-af78-b5c1cf6bcb6d",
    ]
    .map(Into::into)
    .to_vec();
    let launch = Launch::parse(&args).unwrap();
    assert!(!launch.passthrough);
    assert!(launch.persistent.is_empty());
    assert_eq!(
        launch.initial,
        [
            "resume".into(),
            "01a13793-4b7a-7092-af78-b5c1cf6bcb6d".into(),
            "-C".into(),
            std::env::current_dir().unwrap().into_os_string()
        ]
    );
}

#[test]
fn non_interactive_commands_pass_through() {
    for args in [
        vec!["exec"],
        vec!["login"],
        vec!["--version"],
        vec!["--help"],
    ] {
        let launch = Launch::parse(&args.into_iter().map(Into::into).collect::<Vec<_>>()).unwrap();
        assert!(launch.passthrough);
    }
}

#[test]
fn interactive_launches_are_supervised_not_passthrough() {
    for args in [
        vec![],
        vec!["-m", "gpt-5.6-luna"],
        vec!["resume", "abc-123"],
    ] {
        let launch = Launch::parse(&args.into_iter().map(Into::into).collect::<Vec<_>>()).unwrap();
        assert!(!launch.passthrough);
    }
}

#[test]
fn bare_resume_picker_is_supervised_and_reparsable_for_preparation() {
    let launch = Launch::parse(&["resume".into()]).unwrap();
    assert_eq!(
        launch.initial.first(),
        Some(&std::ffi::OsString::from("resume"))
    );
    assert!(!launch.passthrough);
    assert_eq!(
        Launch::parse(&launch.initial).unwrap().initial,
        launch.initial
    );

    for args in [
        vec!["resume", "-m", "gpt-5.6-luna"],
        vec!["resume", "-C", "."],
        vec!["--remote", "unix:///tmp/pisolino-picker.sock", "resume"],
    ] {
        let args = args.into_iter().map(Into::into).collect::<Vec<_>>();
        let launch = Launch::parse(&args).unwrap();
        assert!(launch.initial.iter().any(|arg| arg == "resume"));
        assert!(!launch.passthrough);
        assert_eq!(
            Launch::parse(&launch.initial).unwrap().initial,
            launch.initial
        );
    }
}

#[test]
fn unknown_agents_and_invalid_scenes_produce_clear_errors() {
    assert!(adapter::driver("other", &[]).is_err());
    let args = ["--scene", "unknown", "--", "codex"]
        .map(Into::into)
        .to_vec();
    assert!(Config::parse(args).is_err());
}

#[test]
fn initial_arguments_are_consumed_once_and_never_replayed() {
    let mut driver = adapter::driver("codex", &["initial prompt".into()]).unwrap();
    assert!(driver.initial_args().contains(&"initial prompt".into()));
    assert!(driver.initial_args().is_empty());
}
