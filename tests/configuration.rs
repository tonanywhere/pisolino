use agent_idle::{adapter, adapter::codex::Launch, config::Config};

#[test]
fn unsafe_or_ambiguous_launch_forms_fail_before_terminal_allocation() {
    for args in [
        vec!["--no-daemon"],
        vec!["--remote", "unix://"],
        vec!["-c", "model=x"],
        vec!["-p", "custom"],
        vec!["--add-dir", "/tmp"],
        vec!["--worktree"],
        vec!["resume"],
        vec!["exec"],
        vec!["--last"],
        vec!["-m"],
    ] {
        assert!(Launch::parse(&args.into_iter().map(Into::into).collect::<Vec<_>>()).is_err());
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
