use super::*;
use crate::adapter::AgentState;
use serde_json::{json, Value};
use std::ffi::OsString;

#[test]
fn side_sessions_keep_restricted_permissions_when_a_global_profile_is_selected() {
    let mut adapter = Codex::new(Vec::new());
    adapter.permissions = Some("workspace_write".into());
    let mut request = json!({"method": "thread/start", "params": {
        "ephemeral": true, "threadSource": "thread_title", "sandbox": "read-only"
    }});
    assert!(!adapter.prepare_client(&mut request));
    assert_eq!(request["params"]["sandbox"], "read-only");
    assert!(request["params"]["permissions"].is_null());
}

#[test]
fn profile_flag_is_captured_in_every_accepted_shape() {
    for args in [
        vec!["-p", "deepseek"],
        vec!["--profile", "deepseek"],
        vec!["-p=deepseek"],
        vec!["--profile=deepseek"],
        vec!["-pdeepseek"],
    ] {
        let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
        let launch = Launch::parse(&args).unwrap();
        assert_eq!(launch.profile.as_deref(), Some("deepseek"), "{args:?}");
        assert!(
            launch.replayed_options.contains(&"-p".into())
                || launch.replayed_options.iter().any(|arg| {
                    let value = arg.to_string_lossy();
                    value.starts_with("-p") || value.starts_with("--profile")
                })
        );
    }
    assert_eq!(Launch::parse(&[]).unwrap().profile, None);
    for args in [
        vec!["-p", "good", "-p=../x"],
        vec!["-p", "good", "--profile="],
        vec!["-p", "good", "-p"],
        vec!["-p", "good", "--profile", ""],
    ] {
        let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
        assert_eq!(Launch::parse(&args).unwrap().profile, None, "{args:?}");
    }
}

#[test]
fn profile_overrides_refuse_anything_codex_must_layer() {
    let flat = concat!(
        "# Codex profile for DeepSeek\n",
        "model_provider = \"deepseek\"\n",
        "model = \"deepseek-flash\"\n",
        "model_context_window = 1048576\n",
        "model_catalog_json = \"~/.codex/models.json\"\n",
        "web_search = \"disabled\" # trailing comment\n",
        "show_raw_agent_reasoning = true\n",
        "model_reasoning_summary = \"a \\\" # b\"\n",
    );
    assert_eq!(
        profile_overrides(flat),
        Some(
            vec![
                "model_provider=\"deepseek\"",
                "model=\"deepseek-flash\"",
                "model_context_window=1048576",
                "model_catalog_json=\"~/.codex/models.json\"",
                "web_search=\"disabled\"",
                "show_raw_agent_reasoning=true",
                "model_reasoning_summary=\"a \\\" # b\"",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect()
        )
    );
    for unsupported in [
        "model_provider = \"deepseek\"\n[permissions.workspace_write]\nextends = \":workspace\"\n",
        "model_provider = \"deepseek\"\nsandbox_permissions = [\"disk\"]\n",
        "model_provider = \"deepseek\"\nsandbox = { mode = \"read-only\" }\n",
        "model_provider = \"deepseek\"\npersonality = \"\"\"multi\nline\"\"\"\n",
        "not a key value line\n",
    ] {
        assert_eq!(profile_overrides(unsupported), None, "{unsupported}");
    }
}

#[test]
fn explicit_permission_arguments_disable_default_profile_injection() {
    for (args, replayed) in [
        (vec!["--sandbox=read-only"], vec![]),
        (vec!["-s", "read-only"], vec![]),
        (vec!["-sread-only"], vec![]),
        (vec!["-s=read-only"], vec![]),
        (vec!["--ask-for-approval=never"], vec![]),
        (vec!["-a", "never"], vec![]),
        (vec!["--approve-for-me"], vec![]),
        (vec!["--not-so-yolo"], vec![]),
        (vec!["--dangerously-bypass-approvals-and-sandbox"], vec![]),
        (vec!["--yolo"], vec![]),
        (vec!["-c", "sandbox_mode=\"read-only\""], vec![]),
        (
            vec!["-c", "sandbox_workspace_write.network_access=false"],
            vec![],
        ),
        (vec!["-c", "approval_policy=\"never\""], vec![]),
        (vec!["-c", "permissions.foo.bar=1"], vec![]),
        (vec!["--profile", "custom"], vec!["--profile", "custom"]),
        (vec!["--profile=custom"], vec!["--profile=custom"]),
        (vec!["-p", "custom"], vec!["-p", "custom"]),
        (vec!["-p=custom"], vec!["-p=custom"]),
        (vec!["-pcustom"], vec!["-pcustom"]),
    ] {
        let launch = Launch::parse(&launch_args(&args)).unwrap();
        assert!(launch.explicit_permissions, "{args:?}");
        assert!(!launch.unsupervised, "{args:?}");
        assert_eq!(launch.replayed_options, launch_args(&replayed), "{args:?}");
        if matches!(
            args[0],
            "-p" | "--profile" | "-p=custom" | "--profile=custom" | "-pcustom"
        ) {
            assert_eq!(launch.profile.as_deref(), Some("custom"), "{args:?}");
        }
    }
    for args in [
        vec!["-c", "model=\"gpt-5\""],
        vec!["--config=model=gpt-5"],
        vec!["-cmodel=gpt-5"],
        vec!["-c", "sandbox_modes=x"],
        vec!["-c", "sandbox_mode"],
        vec!["-c", "model=\"a=sandbox_mode\""],
    ] {
        let launch = Launch::parse(&launch_args(&args)).unwrap();
        assert!(!launch.explicit_permissions, "{args:?}");
        assert_eq!(launch.replayed_options, launch_args(&args), "{args:?}");
    }
}

fn launch_args(args: &[&str]) -> Vec<OsString> {
    args.iter().copied().map(OsString::from).collect()
}

#[test]
fn unmapped_options_launch_unsupervised() {
    for args in [
        vec!["--x"],
        vec!["--x", "value"],
        vec!["--x=value"],
        vec!["-z"],
        vec!["-z=value"],
        vec!["--x", "prompt"],
        vec!["--x", "value", "prompt"],
        vec!["--x=value", "prompt"],
        vec!["-z", "prompt"],
        vec!["-z=value", "prompt"],
        vec!["--full-auto"],
        vec!["--full-auto", "prompt"],
        vec!["--no-daemon"],
        vec!["--add-dir", "/tmp"],
        vec!["--add-dir", "--sandbox"],
        vec!["--remote-auth-token-env", "TOKEN"],
        vec!["hello", "--unknown", "--help"],
    ] {
        let original = launch_args(&args);
        let launch = Launch::parse(&original).unwrap();
        assert!(launch.unsupervised, "{args:?}");
        assert!(matches!(
            agent(&original, true).unwrap(),
            Agent::Unsupervised { args: unchanged, exec: true, .. } if unchanged == original
        ));
    }
}

#[test]
fn piped_stdin_runs_unsupervised() {
    for args in [
        vec!["resume", "session-id", "-m", "gpt-5"],
        vec!["-C", "/tmp", "prompt"],
        vec![],
    ] {
        let original = launch_args(&args);
        assert!(matches!(
            agent(&original, false).unwrap(),
            Agent::Unsupervised { program: "codex", args: unchanged, exec: true }
                if unchanged == original
        ));
    }
}

#[test]
fn unsupervised_codex_replaces_pisolino() {
    let args = launch_args(&["exec", "task"]);
    assert!(matches!(
        agent(&args, true).unwrap(),
        Agent::Unsupervised { program: "codex", args: unchanged, exec: true }
            if unchanged == args
    ));
}

#[test]
fn worktree_is_supervised_but_not_replayed() {
    let launch = Launch::parse(&launch_args(&["--worktree", "-m", "gpt-5", "task"])).unwrap();
    assert!(!launch.unsupervised);
    assert_eq!(launch.replayed_options, launch_args(&["-m", "gpt-5"]));
    let mut expected = launch_args(&["--worktree", "-m", "gpt-5", "task"]);
    expected.push("-C".into());
    expected.push(launch.cwd.clone().into_os_string());
    assert_eq!(launch.initial, expected);
    assert!(
        Launch::parse(&launch_args(&["--worktree", "exec", "task"]))
            .unwrap()
            .unsupervised
    );
}

#[test]
fn permission_aliases_are_supervised() {
    for alias in ["--yolo", "--not-so-yolo"] {
        let launch = Launch::parse(&launch_args(&[alias, "prompt"])).unwrap();
        assert!(!launch.unsupervised, "{alias}");
        assert!(launch.explicit_permissions, "{alias}");
        assert!(launch.replayed_options.is_empty(), "{alias}");
    }
    let launch = Launch::parse(&launch_args(&["--remote", "--yolo"])).unwrap();
    assert!(launch.explicit_permissions);
    assert!(launch.replayed_options.is_empty());
}

#[test]
fn resume_with_a_permission_option_runs_unsupervised() {
    for args in [
        vec!["resume", "session-id", "--yolo"],
        vec!["--yolo", "resume", "session-id"],
        vec!["fork", "session-id", "-s", "read-only"],
        vec!["resume", "session-id", "-c", "sandbox_mode=read-only"],
    ] {
        let original = launch_args(&args);
        assert!(Launch::parse(&original).unwrap().unsupervised, "{args:?}");
        assert!(matches!(
            agent(&original, true).unwrap(),
            Agent::Unsupervised { args: unchanged, exec: true, .. } if unchanged == original
        ));
    }
    for args in [
        vec!["resume", "session-id", "-p", "custom"],
        vec!["resume", "session-id", "-c", "model=gpt-5"],
        vec!["--yolo", "session-id"],
    ] {
        assert!(
            !Launch::parse(&launch_args(&args)).unwrap().unsupervised,
            "{args:?}"
        );
    }
}

#[test]
fn mapped_option_before_subcommand_is_classified() {
    assert!(
        Launch::parse(&launch_args(&["--yolo", "exec", "task"]))
            .unwrap()
            .unsupervised
    );
    assert!(
        Launch::parse(&launch_args(&["--yolo", "--help"]))
            .unwrap()
            .unsupervised
    );
    let launch = Launch::parse(&launch_args(&["-m", "exec", "hello"])).unwrap();
    assert!(!launch.unsupervised);
    assert_eq!(launch.replayed_options, launch_args(&["-m", "exec"]));
    let launch = Launch::parse(&launch_args(&["--yolo", "hello", "exec"])).unwrap();
    assert!(!launch.unsupervised);
    assert!(launch.explicit_permissions);
}

#[test]
fn non_interactive_subcommands_launch_unsupervised() {
    let interactive: Vec<&str> = SUBCOMMANDS
        .iter()
        .filter(|entry| entry.interactive)
        .flat_map(|entry| entry.names)
        .copied()
        .collect();
    assert_eq!(interactive, ["resume", "fork"]);
    for name in ["resume", "fork"] {
        assert!(
            !Launch::parse(&launch_args(&[name])).unwrap().unsupervised,
            "{name}"
        );
    }
    for name in [
        "agents",
        "exec",
        "e",
        "review",
        "login",
        "logout",
        "mcp",
        "plugin",
        "app-server",
        "remote-control",
        "completion",
        "update",
        "doctor",
        "sandbox",
        "debug",
        "apply",
        "a",
        "queue",
        "archive",
        "delete",
        "migrate-rollouts",
        "migrate-nfs-db",
        "unarchive",
        "cloud",
        "exec-server",
        "features",
        "help",
    ] {
        assert!(
            Launch::parse(&launch_args(&[name])).unwrap().unsupervised,
            "{name}"
        );
    }
}

#[test]
fn prompt_words_after_the_first_positional_are_not_subcommands() {
    for (args, replayed) in [
        (vec!["fix", "the", "help", "text"], vec![]),
        (vec!["hello", "exec"], vec![]),
        (vec!["resume", "session-id", "exec"], vec![]),
        (vec!["fork", "session-id", "review"], vec![]),
        (vec!["-", "exec"], vec![]),
        (vec!["--yolo", "hello", "exec"], vec![]),
    ] {
        let launch = Launch::parse(&launch_args(&args)).unwrap();
        assert!(!launch.unsupervised, "{args:?}");
        assert_eq!(launch.replayed_options, launch_args(&replayed), "{args:?}");
        let mut expected = launch_args(&args);
        expected.push(OsString::from("-C"));
        expected.push(launch.cwd.clone().into_os_string());
        assert_eq!(launch.initial, expected, "{args:?}");
    }
}

#[test]
fn non_utf8_tokens_keep_the_launch_classified() {
    use std::os::unix::ffi::OsStringExt;

    let invalid = OsString::from_vec(vec![0xff]);
    let args = vec![invalid.clone(), OsString::from("exec")];
    let launch = Launch::parse(&args).unwrap();
    assert!(!launch.unsupervised);
    assert!(launch.replayed_options.is_empty());
    assert_eq!(&launch.initial[..2], &args[..]);

    let args = vec![invalid.clone(), OsString::from("--yolo")];
    let launch = Launch::parse(&args).unwrap();
    assert!(!launch.unsupervised);
    assert!(launch.explicit_permissions);
    assert!(launch.replayed_options.is_empty());

    let args = vec![OsString::from("-m"), invalid];
    let launch = Launch::parse(&args).unwrap();
    assert!(!launch.unsupervised);
    assert_eq!(launch.replayed_options, args);

    let args = vec![
        OsString::from_vec(vec![b'-', 0xff]),
        OsString::from("prompt"),
    ];
    assert!(Launch::parse(&args).unwrap().unsupervised);
}

#[test]
fn non_utf8_cwd_value_sets_the_launch_directory() {
    use std::os::unix::ffi::OsStringExt;

    let base = tempfile::TempDir::new().unwrap();
    let mut bytes = base.path().as_os_str().as_encoded_bytes().to_vec();
    bytes.extend_from_slice(b"/d\xff");
    let directory = OsString::from_vec(bytes);
    std::fs::create_dir_all(std::path::Path::new(&directory)).unwrap();

    let args = vec![OsString::from("-C"), directory.clone()];
    let launch = Launch::parse(&args).unwrap();
    assert_eq!(
        launch.cwd,
        std::fs::canonicalize(std::path::Path::new(&directory)).unwrap()
    );
    assert_eq!(launch.initial, args);
}

#[test]
fn compact_forms_parse_for_compact_options() {
    let launch = Launch::parse(&launch_args(&["-mmodel"])).unwrap();
    assert_eq!(launch.replayed_options, launch_args(&["-mmodel"]));
    let launch = Launch::parse(&launch_args(&["-m=model"])).unwrap();
    assert_eq!(launch.replayed_options, launch_args(&["-m=model"]));

    let launch = Launch::parse(&launch_args(&["-sread-only"])).unwrap();
    assert!(launch.explicit_permissions);
    assert!(launch.replayed_options.is_empty());

    let launch = Launch::parse(&launch_args(&["-anever"])).unwrap();
    assert!(launch.explicit_permissions);
    assert!(launch.replayed_options.is_empty());

    let launch = Launch::parse(&launch_args(&["-pcustom"])).unwrap();
    assert_eq!(launch.profile.as_deref(), Some("custom"));
    assert!(launch.explicit_permissions);
    assert_eq!(launch.replayed_options, launch_args(&["-pcustom"]));

    let launch = Launch::parse(&launch_args(&["-cmodel=gpt-5"])).unwrap();
    assert!(!launch.explicit_permissions);
    assert_eq!(launch.replayed_options, launch_args(&["-cmodel=gpt-5"]));
    assert!(
        Launch::parse(&launch_args(&["-csandbox_mode=read-only"]))
            .unwrap()
            .explicit_permissions
    );
    assert!(
        Launch::parse(&launch_args(&["-c=sandbox_mode=read-only"]))
            .unwrap()
            .explicit_permissions
    );
    assert!(Launch::parse(&launch_args(&["-csandbox_mode=read-only"]))
        .unwrap()
        .replayed_options
        .is_empty());

    let launch = Launch::parse(&launch_args(&["-C/tmp"])).unwrap();
    assert_eq!(launch.cwd, PathBuf::from("/tmp"));
    assert_eq!(launch.initial, launch_args(&["-C/tmp"]));

    let launch = Launch::parse(&launch_args(&["-i/tmp/one.png"])).unwrap();
    assert!(launch.replayed_options.is_empty());
    assert!(launch.initial.contains(&OsString::from("-i/tmp/one.png")));

    for args in [vec!["-zvalue"], vec!["-z=value"], vec!["-hvalue"]] {
        assert!(
            Launch::parse(&launch_args(&args)).unwrap().unsupervised,
            "{args:?}"
        );
    }
}

#[test]
fn text_permission_rewrite_preserves_unknown_payloads_and_state() {
    let mut adapter = Codex::new(Vec::new());
    adapter.permissions = Some("workspace_write".into());
    let mut text: tungstenite::Utf8Bytes = r#"{"unknown":{"attachments":[1,2,3]},"method":"thread/start","params":{"input":[{"text":"keep"}],"permissions":null,"sandbox":{"preserve":true}},"id":7}"#.into();
    assert!(adapter.prepare_client_text(&mut text));
    let value: Value = serde_json::from_str(text.as_str()).unwrap();
    assert_eq!(value["unknown"]["attachments"], json!([1, 2, 3]));
    assert_eq!(value["params"]["input"], json!([{"text": "keep"}]));
    assert_eq!(value["params"]["permissions"], "workspace_write");
    assert!(value["params"]["sandbox"].is_null());
    assert!(adapter.pending.contains_key(&(0, "7".into())));
    assert_eq!(adapter.session_selections, 1);
}

#[test]
fn text_permission_rewrite_injects_missing_and_null_params() {
    for input in [
        r#"{"before":1,"method":"thread/start","after":2}"#,
        r#"{"before":1,"method":"thread/start","params":null,"after":2}"#,
    ] {
        let mut adapter = Codex::new(Vec::new());
        adapter.permissions = Some("workspace_write".into());
        let mut text: tungstenite::Utf8Bytes = input.into();
        assert!(adapter.prepare_client_text(&mut text));
        let value: Value = serde_json::from_str(text.as_str()).unwrap();
        assert_eq!(value["params"]["permissions"], "workspace_write");
        assert!(value["params"]["sandbox"].is_null());
        assert_eq!(value["before"], json!(1));
        assert_eq!(value["after"], json!(2));
    }
}

#[test]
fn duplicate_agent_status_without_status_erases_previous_state() {
    let later_updates = [
        r#"{"method":"item/completed","params":{"threadId":"target","item":{"type":"collabAgentToolCall","receiverThreadIds":["receiver"],"agentsStates":{"receiver":{"status":null}}}}}"#,
        r#"{"method":"item/completed","params":{"threadId":"target","item":{"type":"collabAgentToolCall","receiverThreadIds":["receiver"],"agentsStates":{"receiver":{}}}}}"#,
    ];
    for later in later_updates {
        let mut adapter = Codex::new(Vec::new());
        let mut request: tungstenite::Utf8Bytes =
            r#"{"id":1,"method":"thread/start","params":{}}"#.into();
        assert!(!adapter.prepare_client_text(&mut request));
        adapter.observe_server_text(
                r#"{"id":1,"result":{"cwd":"/tmp","thread":{"id":"target","status":{"type":"idle"},"turns":[1]}}}"#,
            );
        adapter.observe_server_text(
                r#"{"method":"item/completed","params":{"threadId":"target","item":{"type":"collabAgentToolCall","receiverThreadIds":["receiver"],"agentsStates":{"receiver":{"status":"completed"}}}}}"#,
            );
        assert_eq!(adapter.state(), AgentState::Idle);
        adapter.observe_server_text(later);
        assert_eq!(adapter.state(), AgentState::Unknown);
    }
}

#[test]
fn value_observation_keeps_state_with_deep_unknown_value() {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client(&json!({"id": 1, "method": "thread/start", "params": {}}));
    let mut ignored = Value::Bool(true);
    for _ in 0..200 {
        ignored = Value::Array(vec![ignored]);
    }
    let mut response = json!({
        "id": 1,
        "result": {
            "cwd": "/tmp",
            "thread": {
                "id": "target",
                "status": {"type": "idle"},
                "turns": [1]
            }
        }
    });
    response
        .as_object_mut()
        .expect("response object")
        .insert("ignored".into(), ignored);
    adapter.observe_server(&response);
    assert_eq!(adapter.state(), AgentState::Idle);
}

#[test]
fn reconnect_reset_restores_launch_workspace_observation() {
    let mut adapter = Codex::with_config(Vec::new(), None, 1);
    adapter.workspace_count = 2;
    let reset = adapter.reset_connection();
    assert_eq!(reset.workspace_count, 1);
}
#[test]
fn invalid_ignored_bodies_invalidate_actual_state() {
    const DEPTH_127: &str = concat!(
        r#"{"ignored":"#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[["#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]"#,
    );
    for ignored_body in [r#"{"ignored":"\uD800"}"#, DEPTH_127] {
        let mut adapter = Codex::new(Vec::new());
        let mut request: tungstenite::Utf8Bytes =
            r#"{"id":1,"method":"thread/start","params":{}}"#.into();
        assert!(!adapter.prepare_client_text(&mut request));
        adapter.observe_server_text(
                r#"{"id":1,"result":{"cwd":"/tmp","thread":{"id":"target","status":{"type":"idle"},"turns":[1]}}}"#,
            );
        assert_eq!(adapter.state(), AgentState::Idle);
        adapter.observe_server_text(ignored_body);
        assert_eq!(adapter.state(), AgentState::Unknown, "{ignored_body}");
    }
}
