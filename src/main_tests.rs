use super::{usage, wants_help, wants_version};

#[test]
fn usage_lists_every_builtin_shellsaver() {
    let names = pisolino::shellsaver::names().collect::<Vec<_>>().join("|");
    assert!(usage().contains(&format!("[--shellsaver {names}]")));
}

#[test]
fn usage_lists_shellsaver_commands() {
    assert!(usage().contains("pisolino shellsaver list"));
    assert!(usage().contains("pisolino shellsaver preview NAME"));
    assert!(usage().contains("pisolino shellsaver set NAME"));
}

#[test]
fn usage_lists_init_command() {
    assert!(usage().contains("pisolino init bash|zsh"));
}

#[test]
fn only_supervisor_arguments_request_supervisor_help() {
    assert!(wants_help(&["--help", "--", "codex"].map(Into::into)));
    assert!(!wants_help(&["--", "codex", "--help"].map(Into::into)));
    assert!(!wants_help(
        &["--", "codex", "--", "prompt", "--help"].map(Into::into)
    ));
}

#[test]
fn only_supervisor_arguments_request_supervisor_version() {
    for flag in ["-v", "-V", "-version", "--version"] {
        assert!(wants_version(&[flag, "--", "codex"].map(Into::into)));
    }
    assert!(!wants_version(
        &["--", "codex", "--version"].map(Into::into)
    ));
    assert!(!wants_version(&["--", "omp", "-v"].map(Into::into)));
}

#[test]
fn reporter_subcommands_come_from_the_adapter_registry() {
    assert!(pisolino::adapter::reporter(std::ffi::OsStr::new("__claude-hook")).is_some());
    assert!(pisolino::adapter::reporter(std::ffi::OsStr::new("claude")).is_none());
}
