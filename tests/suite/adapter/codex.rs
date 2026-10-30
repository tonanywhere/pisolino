mod protocol;

use crate::adapter::codex::*;
use crate::adapter::AgentState;
use serde_json::{json, Value};
use std::ffi::OsString;

#[test]
fn feature_threads_keep_restricted_permissions_when_a_global_profile_is_selected() {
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
            launch.persistent.contains(&"-p".into())
                || launch.persistent.iter().any(|arg| {
                    let value = arg.to_string_lossy();
                    value.starts_with("-p") || value.starts_with("--profile")
                })
        );
    }
    assert_eq!(Launch::parse(&[]).unwrap().profile, None);
    // A later unusable flag must not leave an earlier name in effect.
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
    for args in [
        vec!["--sandbox=read-only"],
        vec!["-sread-only"],
        vec!["--ask-for-approval=never"],
        vec!["-c", "sandbox_mode=\"read-only\""],
        vec!["-c", "sandbox_workspace_write.network_access=false"],
        vec!["-c", "approval_policy=\"never\""],
        vec!["--profile", "custom"],
        vec!["--profile=custom"],
        vec!["-p", "custom"],
        vec!["-p=custom"],
        vec!["-pcustom"],
    ] {
        let launch = Launch::parse(&args.into_iter().map(Into::into).collect::<Vec<_>>()).unwrap();
        assert!(launch.explicit_permissions());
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
    assert_eq!(adapter.selections, 1);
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
