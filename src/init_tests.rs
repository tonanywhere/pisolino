use super::{action, Action, BASH, ZSH};

fn action_for(args: &[&str]) -> crate::Result<Action> {
    let args: Vec<std::ffi::OsString> = args.iter().map(Into::into).collect();
    action(&args)
}

fn wrapper(args: &[&str]) -> &'static str {
    match action_for(args).unwrap() {
        Action::Wrapper(wrapper) => wrapper,
        Action::Help => panic!("expected a wrapper, got help"),
    }
}

fn error(args: &[&str]) -> String {
    action_for(args).unwrap_err().to_string()
}

#[test]
fn bash_prints_the_bash_wrapper() {
    assert_eq!(wrapper(&["bash"]), BASH);
}

#[test]
fn zsh_prints_the_zsh_wrapper() {
    assert_eq!(wrapper(&["zsh"]), ZSH);
}

#[test]
fn no_argument_is_an_error() {
    assert!(error(&[]).contains("expected bash or zsh"));
}

#[test]
fn unknown_shell_is_an_error_naming_it() {
    assert!(error(&["fish"]).contains("unknown shell: fish"));
}

#[test]
fn extra_argument_is_an_error() {
    assert!(error(&["bash", "zsh"]).contains("unexpected argument: zsh"));
}

#[test]
fn help_wins_over_an_invalid_shell() {
    assert!(matches!(
        action_for(&["fish", "--help"]).unwrap(),
        Action::Help
    ));
}

#[test]
fn help_flags_print_the_init_usage() {
    for flag in ["-h", "--help"] {
        assert!(matches!(action_for(&[flag]).unwrap(), Action::Help));
    }
}
