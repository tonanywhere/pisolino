use pisolino::{
    adapter,
    adapter::{
        codex::{self, Launch},
        omp, opencode, pi, Agent,
    },
    config::Config,
};

#[test]
fn mapped_options_keep_the_launch_supervised() {
    for args in [
        vec!["--remote"],
        vec!["-c", "model=x"],
        vec!["-p", "custom"],
        vec!["--worktree"],
        vec!["--last"],
        vec!["-m"],
        vec!["resume", "--last"],
    ] {
        let launch = Launch::parse(&args.into_iter().map(Into::into).collect::<Vec<_>>()).unwrap();
        assert!(!launch.unsupervised);
    }
}

#[test]
fn transport_conflicts_run_plain_codex_unsupervised() {
    let args = ["--add-dir", "/tmp"].map(std::ffi::OsString::from).to_vec();
    assert!(matches!(
        codex::agent(&args, true).unwrap(),
        Agent::Unsupervised { args: unchanged, .. } if unchanged == args
    ));
}

#[test]
fn supervised_launch_preserves_arbitrary_option_values_for_resume() {
    let args: Vec<std::ffi::OsString> = ["--profile", "custom", "-c", "model=x", "initial prompt"]
        .map(Into::into)
        .to_vec();
    let launch = Launch::parse(&args).unwrap();
    let expected: Vec<std::ffi::OsString> = ["--profile", "custom", "-c", "model=x"]
        .map(Into::into)
        .to_vec();
    assert_eq!(launch.replayed_options, expected);
    assert_eq!(&launch.initial[..args.len()], args);
}

#[test]
fn attached_cwd_is_preserved_without_duplicate_injection() {
    let launch = Launch::parse(&["-C/tmp".into(), "initial prompt".into()]).unwrap();
    assert_eq!(launch.cwd, std::path::PathBuf::from("/tmp"));
    assert_eq!(
        launch.initial,
        ["-C/tmp", "initial prompt"].map(std::ffi::OsString::from)
    );
}

#[test]
fn noninteractive_aliases_are_exact_unsupervised_launches_after_options() {
    for args in [
        vec!["--profile", "custom", "exec", "echo"],
        vec!["--profile", "custom", "e", "echo"],
        vec!["--profile", "custom", "apply", "task"],
        vec!["--profile", "custom", "a", "task"],
        vec!["-pcustom", "e", "echo"],
        vec!["resume", "--help"],
        vec!["resume", "session-id", "--help"],
        vec!["fork", "-h"],
        vec!["fork", "session-id", "--help"],
    ] {
        let args = args.into_iter().map(Into::into).collect::<Vec<_>>();
        let launch = Launch::parse(&args).unwrap();
        assert!(launch.unsupervised);
        assert!(matches!(
            codex::agent(&args, true).unwrap(),
            Agent::Unsupervised { args: unchanged, .. } if unchanged == args
        ));
    }
}

#[test]
fn interactive_subcommand_positionals_do_not_promote_noninteractive_names() {
    for args in [
        vec!["fork", "exec"],
        vec!["resume", "session-id", "exec"],
        vec!["fork", "session-id", "--"],
    ] {
        let args = args.into_iter().map(Into::into).collect::<Vec<_>>();
        assert!(!Launch::parse(&args).unwrap().unsupervised);
    }
}

#[test]
fn help_flags_after_positionals_skip_option_values_and_boundaries() {
    for args in [
        vec!["-help"],
        vec!["-version"],
        vec!["hello", "-version"],
        vec!["fork", "help", "-help"],
        vec!["hello", "--help"],
        vec!["resume", "session-id", "prompt", "--help"],
        vec!["resume", "exec", "--help"],
        vec!["fork", "help", "-h"],
    ] {
        let args = args.into_iter().map(Into::into).collect::<Vec<_>>();
        assert!(Launch::parse(&args).unwrap().unsupervised);
    }
    for args in [
        vec!["hello", "--profile", "--help"],
        vec!["hello", "--", "--help"],
    ] {
        let args = args.into_iter().map(Into::into).collect::<Vec<_>>();
        assert!(!Launch::parse(&args).unwrap().unsupervised);
    }
}

#[test]
fn image_values_are_not_commands_and_codex_help_stays_unsupervised() {
    for args in [
        vec!["--image", "/tmp/one.png", "exec"],
        vec!["--image=/tmp/one.png", "exec"],
        vec!["-i", "/tmp/one.png", "exec"],
        vec!["-i/tmp/one.png", "exec"],
        vec!["resume", "--", "--help"],
        vec!["fork", "--", "-h"],
    ] {
        let args = args.into_iter().map(Into::into).collect::<Vec<_>>();
        assert!(!Launch::parse(&args).unwrap().unsupervised);
    }
    for args in [
        vec!["exec", "--image", "/tmp/one.png"],
        vec!["--image", "/tmp/one.png", "exec", "--help"],
    ] {
        let args = args.into_iter().map(Into::into).collect::<Vec<_>>();
        assert!(Launch::parse(&args).unwrap().unsupervised);
    }
}

#[test]
fn fork_remains_supervised_after_options() {
    let launch = Launch::parse(&[
        "--profile".into(),
        "custom".into(),
        "fork".into(),
        "prompt".into(),
    ])
    .unwrap();
    assert!(!launch.unsupervised);
}

#[test]
fn noninteractive_commands_remain_exact_unsupervised_launches() {
    let args = ["exec", "--profile", "custom", "echo"]
        .map(Into::into)
        .to_vec();
    let launch = Launch::parse(&args).unwrap();
    assert!(launch.unsupervised);
    assert!(matches!(
        codex::agent(&args, true).unwrap(),
        Agent::Unsupervised { args: unchanged, .. } if unchanged == args
    ));
}

#[test]
fn launch_only_options_stay_out_of_replay() {
    let args = ["--worktree", "initial prompt"].map(Into::into).to_vec();
    let launch = Launch::parse(&args).unwrap();
    assert!(launch.replayed_options.is_empty());
    assert_eq!(&launch.initial[..2], args);
}

#[test]
fn inline_images_are_not_replayed_and_inline_remote_is_replaced() {
    let args = [
        "--image=/tmp/image.png",
        "--remote=unix:///tmp/external.sock",
        "--profile",
        "custom",
        "initial prompt",
    ]
    .map(Into::into)
    .to_vec();
    let launch = Launch::parse(&args).unwrap();
    assert!(launch
        .initial
        .iter()
        .any(|arg| arg == "--image=/tmp/image.png"));
    assert!(!launch
        .initial
        .iter()
        .any(|arg| arg == "--remote=unix:///tmp/external.sock"));
    let expected: Vec<std::ffi::OsString> = ["--profile", "custom"].map(Into::into).to_vec();
    assert_eq!(launch.replayed_options, expected);
}

#[test]
fn hypervisor_arguments_precede_the_option_terminator() {
    let Agent::Supervised(mut driver) =
        codex::agent(&["--".into(), "initial prompt".into()], true).unwrap()
    else {
        panic!("codex must be supervised");
    };
    let initial = driver.initial_args();
    let connected = codex::connected_args(&initial, std::path::Path::new("/tmp/pisolino.sock"));
    let terminator = connected.iter().position(|arg| arg == "--").unwrap();
    let remote = connected.iter().position(|arg| arg == "--remote").unwrap();
    assert!(remote < terminator);
    assert_eq!(connected[terminator + 1], "initial prompt");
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
    assert!(!launch.unsupervised);
    assert!(launch.replayed_options.is_empty());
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
fn non_interactive_commands_are_unsupervised() {
    for args in [
        vec!["exec"],
        vec!["login"],
        vec!["--version"],
        vec!["--help"],
    ] {
        let launch = Launch::parse(&args.into_iter().map(Into::into).collect::<Vec<_>>()).unwrap();
        assert!(launch.unsupervised);
    }
}

#[test]
fn interactive_launches_are_supervised() {
    for args in [
        vec![],
        vec!["-m", "gpt-5.6-luna"],
        vec!["resume", "abc-123"],
    ] {
        let launch = Launch::parse(&args.into_iter().map(Into::into).collect::<Vec<_>>()).unwrap();
        assert!(!launch.unsupervised);
    }
}

#[test]
fn bare_resume_picker_is_supervised_and_reparsable_for_preparation() {
    let launch = Launch::parse(&["resume".into()]).unwrap();
    assert_eq!(
        launch.initial.first(),
        Some(&std::ffi::OsString::from("resume"))
    );
    assert!(!launch.unsupervised);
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
        assert!(!launch.unsupervised);
        assert_eq!(
            Launch::parse(&launch.initial).unwrap().initial,
            launch.initial
        );
    }
}

#[test]
fn unknown_agents_and_invalid_shellsavers_produce_clear_errors() {
    assert!(adapter::agent("other", &[]).is_err());
    let args = ["--shellsaver", "unknown", "--", "codex"]
        .map(Into::into)
        .to_vec();
    assert!(Config::parse(args).is_err());
}

#[test]
fn initial_arguments_are_consumed_once_and_never_replayed() {
    let Agent::Supervised(mut driver) = codex::agent(&["initial prompt".into()], true).unwrap()
    else {
        panic!("codex must be supervised");
    };
    assert!(driver.initial_args().contains(&"initial prompt".into()));
    assert!(driver.initial_args().is_empty());
}

#[test]
fn omp_non_tty_launch_is_unsupervised_and_execs_with_the_original_argv() {
    let args = ["--model", "opus", "initial prompt"]
        .map(std::ffi::OsString::from)
        .to_vec();
    assert!(matches!(
        omp::agent(&args, false).unwrap(),
        Agent::Unsupervised { args: a, exec: true, .. } if a == args
    ));
}

#[test]
fn pi_non_tty_launch_is_unsupervised_and_execs_with_the_original_argv() {
    let args = ["-p", "hi"].map(std::ffi::OsString::from).to_vec();
    assert!(matches!(
        pi::agent(&args, false).unwrap(),
        Agent::Unsupervised { args: a, exec: true, .. } if a == args
    ));
}

#[test]
fn opencode_noninteractive_commands_are_unsupervised_and_exec_the_original_argv() {
    let args = ["run", "hi"].map(std::ffi::OsString::from).to_vec();
    assert!(matches!(
        opencode::agent(&args, true).unwrap(),
        Agent::Unsupervised { program: "opencode", args: a, exec: true } if a == args
    ));
    assert!(matches!(
        opencode::agent(&args, false).unwrap(),
        Agent::Unsupervised { args: a, exec: true, .. } if a == args
    ));
}
