use super::*;
use crate::adapter::omp::tests::args;
use std::ffi::OsStr;

#[test]
fn actual_omp_direct_launches_are_classified_without_promoting_option_values() {
    for values in [
        vec!["-p", "prompt"],
        vec!["--print=true", "prompt"],
        vec!["--mode", "text"],
        vec!["--mode", "json"],
        vec!["--mode", "rpc"],
        vec!["--mode", "acp"],
        vec!["--mode", "rpc-ui"],
        vec!["--mode=rpc"],
        vec!["--help"],
        vec!["-v"],
        vec!["auth"],
        vec!["acp"],
    ] {
        assert!(Launch::parse(&args(&values), true).unwrap().unsupervised);
    }
    for values in [
        vec!["--model", "auth"],
        vec!["--extension", "auth", "prompt"],
        vec!["--unknown-extension", "auth", "prompt"],
    ] {
        assert!(!Launch::parse(&args(&values), true).unwrap().unsupervised);
    }
    assert!(
        !Launch::parse(&args(&["launch", "prompt"]), true)
            .unwrap()
            .unsupervised
    );
    assert!(
        !Launch::parse(&args(&["--", "--help"]), true)
            .unwrap()
            .unsupervised
    );
    assert!(
        Launch::parse(&args(&["anything"]), false)
            .unwrap()
            .unsupervised
    );
}

#[test]
fn every_registered_management_command_bypasses_supervision() {
    for command in MANAGEMENT_COMMANDS {
        assert!(
            Launch::parse(&args(&[command]), true).unwrap().unsupervised,
            "{command}"
        );
    }
}
#[test]
fn trusted_extension_mode_rejects_upstream_forbidden_mixing() {
    assert_eq!(
        Launch::parse(&args(&["--trusted-extension", "/tmp/user.ts"]), true)
            .unwrap()
            .reporter_flag(),
        "--trusted-extension"
    );
    assert_eq!(
        Launch::parse(&args(&["--extension", "/tmp/user.ts"]), true)
            .unwrap()
            .reporter_flag(),
        "--extension"
    );
    assert!(Launch::parse(
        &args(&[
            "--trusted-extension",
            "/tmp/trusted.ts",
            "--extension",
            "/tmp/ordinary.ts",
        ]),
        true,
    )
    .is_err());
}

#[test]
fn injected_extension_preserves_user_extensions_and_option_boundary() {
    let ordinary = Launch::parse(
        &args(&["--extension", "/tmp/user.ts", "--", "prompt"]),
        true,
    )
    .unwrap();
    assert_eq!(
        ordinary.inject_reporter(&ordinary.initial, OsStr::new("/tmp/owned.ts"),),
        args(&[
            "--extension",
            "/tmp/user.ts",
            "--extension",
            "/tmp/owned.ts",
            "--",
            "prompt",
        ])
    );

    let trusted = Launch::parse(
        &args(&["--trusted-extension", "/tmp/user.ts", "prompt"]),
        true,
    )
    .unwrap();
    assert_eq!(
        trusted.inject_reporter(&trusted.initial, OsStr::new("/tmp/owned.ts")),
        args(&[
            "--trusted-extension",
            "/tmp/user.ts",
            "prompt",
            "--trusted-extension",
            "/tmp/owned.ts",
        ])
    );
}

#[test]
fn separator_keeps_flag_shaped_prompt_out_of_classification_and_resume() {
    let launch = Launch::parse(&args(&["--model=opus", "--", "--print", "prompt"]), true).unwrap();
    assert!(!launch.unsupervised);
    assert_eq!(launch.replayed_options, args(&["--model=opus"]));
}
