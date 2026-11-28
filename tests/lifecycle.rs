use pisolino::{
    adapter::{codex::Codex, AgentState},
    lifecycle::IdleTimer,
};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

fn selected() -> Codex {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client(&json!({"id": 7, "method": "thread/start", "params": {}}));
    adapter.observe_server(&json!({"id": 7, "result": {"cwd": "/tmp/a b", "thread": {"id": "exact", "path": concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"), "status": {"type": "idle"}}}}));
    adapter
}

fn observe_schema_response(adapter: &mut Codex, text: bool, response: &Value) {
    if text {
        adapter.observe_server_text(&response.to_string());
    } else {
        adapter.observe_server(response);
    }
}

fn schema_response(id: u64, environments: Option<Value>) -> Value {
    let mut response = json!({"id": id, "result": {"cwd": "/tmp", "thread": {
        "id": "exact", "status": {"type": "idle"}, "turns": [1]
    }}});
    if let Some(environments) = environments {
        response["result"]["thread"]["environments"] = environments;
    }
    response
}

#[test]
fn schema_environments_keep_ambiguity_across_text_and_value_paths() {
    let initial = [
        json!([{"cwd": "/tmp", "environmentId": "fixture", "runtimeWorkspaceRoots": ["/tmp/a", "/tmp/b"]}]),
        json!([
            {"cwd": "/tmp/a", "environmentId": "a", "runtimeWorkspaceRoots": ["/tmp/a"]},
            {"cwd": "/tmp/b", "environmentId": "b", "runtimeWorkspaceRoots": ["/tmp/b"]}
        ]),
    ];
    let sparse = [
        None,
        Some(json!(null)),
        Some(json!([])),
        Some(json!([{
            "cwd": "/tmp/a",
            "environmentId": "a",
            "runtimeWorkspaceRoots": ["/tmp/a"]
        }])),
    ];

    for text in [true, false] {
        for (shape, environments) in initial.iter().enumerate() {
            let mut adapter = Codex::new(Vec::new());
            adapter.observe_client(&json!({"id": 1, "method": "thread/start", "params": {}}));
            observe_schema_response(
                &mut adapter,
                text,
                &schema_response(1, Some(environments.clone())),
            );
            assert_eq!(
                adapter.state(),
                AgentState::Unknown,
                "text={text} shape={shape}"
            );

            for (offset, environments) in sparse.iter().enumerate() {
                let id = (offset + 2) as u64;
                adapter.observe_client(&json!({
                    "id": id,
                    "method": "thread/resume",
                    "params": {}
                }));
                observe_schema_response(
                    &mut adapter,
                    text,
                    &schema_response(id, environments.clone()),
                );
                assert_eq!(
                    adapter.state(),
                    AgentState::Unknown,
                    "text={text} shape={shape} sparse={offset}"
                );
            }
        }
    }
}

#[test]
fn idle_timer_resets_for_input_and_selection_but_never_expires_while_busy() {
    let now = Instant::now();
    let mut timer = IdleTimer::new(Duration::from_secs(5));
    timer.update(AgentState::Idle, Some("a"), now);
    timer.input(now + Duration::from_secs(4));
    assert!(!timer.expired(now + Duration::from_secs(6)));
    timer.update(AgentState::Busy, Some("a"), now + Duration::from_secs(7));
    assert!(!timer.expired(now + Duration::from_secs(99)));
    timer.update(AgentState::Idle, Some("b"), now + Duration::from_secs(100));
    assert!(timer.expired(now + Duration::from_secs(105)));
}

#[test]
fn refused_shutdown_rearms_a_full_timeout() {
    let now = Instant::now();
    let mut timer = IdleTimer::new(Duration::from_secs(5));
    timer.update(AgentState::Idle, Some("exact"), now);
    assert!(timer.expired(now + Duration::from_secs(5)));
    timer.input(now + Duration::from_secs(5));
    timer.update(
        AgentState::Idle,
        Some("exact"),
        now + Duration::from_secs(5),
    );
    assert!(!timer.expired(now + Duration::from_secs(9)));
    assert!(timer.expired(now + Duration::from_secs(10)));
}

#[test]
fn unrelated_status_cannot_make_an_active_turn_idle() {
    let mut adapter = selected();
    adapter.observe_client(&json!({"method": "turn/start", "params": {"threadId": "exact"}}));
    adapter.observe_server(&json!({"method": "thread/status/changed", "params": {"threadId": "other", "status": {"type": "idle"}}}));
    adapter.observe_server(&json!({"method": "turn/completed", "params": {"threadId": "exact"}}));
    assert_eq!(adapter.state(), AgentState::Busy);
}

#[test]
fn two_selections_resume_the_confirmed_exact_target() {
    let mut adapter = selected();
    adapter.observe_client(&json!({"id": "pick", "method": "thread/resume"}));
    assert_eq!(adapter.state(), AgentState::Unknown);
    adapter.observe_server(&json!({"id": "pick", "result": {"cwd": "/tmp/new", "thread": {"id": "second", "status": {"type": "idle"}}}}));
    assert_eq!(
        adapter.resume_args().unwrap(),
        ["resume", "second", "-C", "/tmp/new"].map(std::ffi::OsString::from)
    );
}

#[test]
fn approvals_and_running_descendants_prevent_hibernation() {
    let mut adapter = selected();
    adapter.observe_server(&json!({"id": "approval", "method": "item/commandExecution/requestApproval", "params": {"threadId": "exact"}}));
    assert_eq!(adapter.state(), AgentState::Busy);
    adapter.observe_client(&json!({"id": "approval", "result": {"decision": "accept"}}));
    assert_eq!(adapter.state(), AgentState::Idle);
    adapter.observe_server(&json!({"method": "thread/started", "params": {"thread": {"id": "child", "parentThreadId": "exact", "status": {"type": "active"}}}}));
    assert_eq!(adapter.state(), AgentState::Busy);
}

#[test]
fn zero_timeout_never_hibernates() {
    let mut timer = IdleTimer::new(Duration::ZERO);
    let now = Instant::now();
    timer.update(AgentState::Idle, Some("exact"), now);
    assert!(timer.deadline().is_none());
}

#[test]
fn unsaved_paginated_session_waits_for_a_completed_turn() {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client(&json!({"id": 1, "method": "thread/start"}));
    adapter.observe_server(&json!({"id": 1, "result": {"cwd": "/tmp", "thread": {"id": "new", "historyMode": "paginated", "status": {"type": "idle"}}}}));
    assert_eq!(adapter.state(), AgentState::Unknown);
    adapter.observe_server(&json!({"method": "turn/completed", "params": {"threadId": "new"}}));
    assert_eq!(adapter.state(), AgentState::Idle);
}

#[test]
fn unsaved_codex_conversation_has_no_resume_arguments_for_a_hint() {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client(&json!({"id": 1, "method": "thread/start"}));
    adapter.observe_server(&json!({"id": 1, "result": {"cwd": "/tmp", "thread": {"id": "new", "historyMode": "paginated", "status": {"type": "idle"}}}}));
    assert!(adapter.resume_args().is_err());
    adapter.observe_server(&json!({"method": "turn/completed", "params": {"threadId": "new"}}));
    assert_eq!(
        adapter.resume_args().unwrap(),
        ["resume", "new", "-C", "/tmp"].map(std::ffi::OsString::from)
    );
}

#[test]
fn active_collaboration_blocks_until_completion_is_observed() {
    let mut adapter = selected();
    adapter.observe_server(&json!({"method": "item/completed", "params": {"threadId": "exact", "item": {"type": "collabAgentToolCall", "receiverThreadIds": ["child"], "agentsStates": {"child": {"status": "running"}}}}}));
    assert_eq!(adapter.state(), AgentState::Busy);
    adapter.observe_server(&json!({"method": "item/completed", "params": {"threadId": "exact", "item": {"type": "collabAgentToolCall", "receiverThreadIds": ["child"], "agentsStates": {"child": {"status": "completed"}}}}}));
    assert_eq!(adapter.state(), AgentState::Idle);
}

#[test]
fn hidden_title_thread_blocks_while_active_without_replacing_the_root() {
    let mut adapter = selected();
    let mut request = json!({"id": "title", "method": "thread/start", "params": {
        "ephemeral": true, "threadSource": "thread_title", "sandbox": "read-only"
    }});
    assert!(!adapter.prepare_client(&mut request));
    assert_eq!(request["params"]["sandbox"], "read-only");
    adapter.observe_client(&request);
    assert_eq!(adapter.state(), AgentState::Unknown);
    adapter.observe_server(&json!({"id": "title", "result": {"thread": {
        "id": "hidden", "ephemeral": true, "status": {"type": "active"}
    }}}));
    assert_eq!(adapter.state(), AgentState::Busy);
    assert_eq!(adapter.resume_target().unwrap().session_id, "exact");
    adapter.observe_server(&json!({"method": "thread/closed", "params": {"threadId": "hidden"}}));
    assert_eq!(adapter.state(), AgentState::Idle);
}

#[test]
fn ambiguous_side_chat_never_replaces_the_resume_target() {
    let mut adapter = selected();
    adapter.observe_client(&json!({"id": 9, "method": "thread/fork"}));
    adapter.observe_server(&json!({"id": 9, "result": {"cwd": "/tmp", "thread": {"id": "side", "ephemeral": true, "status": {"type": "idle"}}}}));
    assert_eq!(adapter.state(), AgentState::Unknown);
    assert_eq!(adapter.resume_target().unwrap().session_id, "exact");
}

#[test]
fn a_command_without_an_exit_code_remains_busy_after_tool_completion() {
    let mut adapter = selected();
    adapter.observe_server(&json!({"method": "item/started", "params": {"threadId": "exact", "item": {"type": "commandExecution", "id": "command"}}}));
    adapter.observe_server(&json!({"method": "item/completed", "params": {"threadId": "exact", "item": {"type": "commandExecution", "id": "command", "status": "completed", "exitCode": null}}}));
    assert_eq!(adapter.state(), AgentState::Busy);
    adapter.observe_server(&json!({"method": "item/completed", "params": {"threadId": "exact", "item": {"type": "commandExecution", "id": "command", "status": "completed", "exitCode": 0}}}));
    assert_eq!(adapter.state(), AgentState::Idle);
}

#[test]
fn equal_request_ids_in_opposite_directions_do_not_resolve_an_approval() {
    let mut adapter = selected();
    adapter.observe_server(&json!({"id": 8, "method": "item/commandExecution/requestApproval", "params": {"threadId": "exact"}}));
    adapter.observe_client(
        &json!({"id": 8, "method": "thread/read", "params": {"threadId": "exact"}}),
    );
    assert_eq!(adapter.state(), AgentState::Busy);
    adapter.observe_client(&json!({"id": 8, "result": {"decision": "accept"}}));
    assert_eq!(adapter.state(), AgentState::Idle);
}

#[test]
fn launch_preserves_options_but_removes_prompt_and_attachments_on_resume() {
    use pisolino::adapter::codex::Launch;
    let launch = Launch::parse(
        &[
            "-m",
            "chosen-model",
            "--profile",
            "custom",
            "-i",
            "/tmp/image.png",
            "-C",
            "/tmp",
            "one time prompt",
        ]
        .map(Into::into),
    )
    .unwrap();
    assert_eq!(launch.initial.iter().filter(|arg| *arg == "-C").count(), 1);
    let mut adapter = selected();
    let mut expected = vec![
        "resume",
        "exact",
        "-m",
        "chosen-model",
        "--profile",
        "custom",
        "-C",
        "/tmp/a b",
    ];
    let mut configured = Codex::new(launch.replayed_options);
    configured.observe_client(&json!({"id": 7, "method": "thread/resume"}));
    configured.observe_server(&json!({"id": 7, "result": {"cwd": "/tmp/a b", "thread": {"id": "exact", "status": {"type": "idle"}}}}));
    assert_eq!(
        configured.resume_args().unwrap(),
        expected
            .drain(..)
            .map(std::ffi::OsString::from)
            .collect::<Vec<_>>()
    );
    adapter.invalidate();
    assert_eq!(adapter.state(), AgentState::Unknown);
}

#[test]
fn exact_resume_wake_does_not_replay_picker_options() {
    use pisolino::adapter::codex::Launch;

    let launch = Launch::parse(
        &[
            "resume",
            "exact",
            "--all",
            "--include-non-interactive",
            "--last",
            "--profile",
            "custom",
        ]
        .map(Into::into),
    )
    .unwrap();
    let mut adapter = Codex::new(launch.replayed_options);
    adapter.observe_client(&json!({"id": 7, "method": "thread/resume"}));
    adapter.observe_server(&json!({"id": 7, "result": {"cwd": "/tmp", "thread": {
        "id": "exact", "status": {"type": "idle"}, "turns": [1]
    }}}));
    assert_eq!(
        adapter.resume_args().unwrap(),
        ["resume", "exact", "--profile", "custom", "-C", "/tmp"].map(std::ffi::OsString::from)
    );
}

#[test]
fn resume_args_keep_permission_aliases() {
    use pisolino::adapter::codex::Launch;

    for alias in ["--yolo", "--not-so-yolo"] {
        let launch = Launch::parse(&[alias, "initial prompt"].map(Into::into)).unwrap();
        let mut adapter = Codex::new(launch.replayed_options);
        adapter.observe_client(&json!({"id": 7, "method": "thread/resume"}));
        adapter.observe_server(&json!({"id": 7, "result": {"cwd": "/tmp", "thread": {
            "id": "exact", "status": {"type": "idle"}, "turns": [1]
        }}}));
        assert_eq!(
            adapter.resume_args().unwrap(),
            ["resume", "exact", alias, "-C", "/tmp"].map(std::ffi::OsString::from),
            "{alias}"
        );
    }
}

#[test]
fn connection_scoped_selections_do_not_collide() {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client_from(0, &json!({"id": 1, "method": "thread/start", "params": {}}));
    adapter.observe_client_from(
        1,
        &json!({"id": 1, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(0, &json!({"id": 1, "result": {"cwd": "/tmp/one", "thread": {"id": "one", "status": {"type": "idle"}, "turns": [1]}}}));
    assert_eq!(adapter.resume_target().unwrap().session_id, "one");
    assert_eq!(adapter.state(), AgentState::Unknown);
    adapter.observe_server_from(1, &json!({"id": 1, "result": {"cwd": "/tmp/two", "thread": {"id": "two", "status": {"type": "idle"}, "turns": [1]}}}));
    assert_eq!(adapter.resume_target().unwrap().session_id, "two");
    assert_eq!(adapter.state(), AgentState::Idle);
}

#[test]
fn forgetting_a_connection_drops_its_pending_selection() {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client_from(
        0,
        &json!({"id": 1, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(0, &json!({"id": 1, "result": {"cwd": "/tmp", "thread": {"id": "one", "status": {"type": "idle"}, "turns": [1]}}}));
    adapter.observe_client_from(1, &json!({"id": 2, "method": "thread/start", "params": {}}));
    assert_eq!(adapter.state(), AgentState::Unknown);
    adapter.forget_connection(1);
    assert_eq!(adapter.state(), AgentState::Idle);
}

#[test]
fn closing_the_target_connection_invalidates_while_another_remains() {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client_from(
        0,
        &json!({"id": 1, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(0, &json!({"id": 1, "result": {"cwd": "/tmp", "thread": {"id": "one", "status": {"type": "idle"}, "turns": [1]}}}));
    assert_eq!(adapter.state(), AgentState::Idle);
    adapter.observe_client_from(1, &json!({"id": 2, "method": "thread/start", "params": {}}));
    assert_eq!(adapter.state(), AgentState::Unknown);
    adapter.forget_connection(0);
    assert_eq!(adapter.state(), AgentState::Unknown);
    adapter.observe_server_from(1, &json!({"id": 2, "result": {"cwd": "/tmp/two", "thread": {"id": "two", "status": {"type": "idle"}, "turns": [1]}}}));
    assert_eq!(adapter.state(), AgentState::Idle);
    assert_eq!(adapter.resume_target().unwrap().session_id, "two");
}

#[test]
fn losing_a_busy_target_does_not_leave_stale_busy_state() {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client_from(
        0,
        &json!({"id": 1, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(0, &json!({"id": 1, "result": {"cwd": "/tmp", "thread": {"id": "one", "status": {"type": "idle"}, "turns": [1]}}}));
    adapter.observe_server_from(
        0,
        &json!({"method": "turn/started", "params": {"threadId": "one"}}),
    );
    assert_eq!(adapter.state(), AgentState::Busy);
    adapter.forget_connection(0);
    assert_eq!(adapter.state(), AgentState::Unknown);
    adapter.observe_client_from(
        1,
        &json!({"id": 2, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(1, &json!({"id": 2, "result": {"cwd": "/tmp", "thread": {"id": "two", "status": {"type": "idle"}, "turns": [1]}}}));
    assert_eq!(adapter.state(), AgentState::Idle);
}

#[test]
fn forgetting_a_connection_drops_its_side_session_state() {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client_from(
        0,
        &json!({"id": 1, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(0, &json!({"id": 1, "result": {"cwd": "/tmp", "thread": {"id": "one", "status": {"type": "idle"}, "turns": [1]}}}));
    adapter.observe_client_from(
        0,
        &json!({"id": 2, "method": "thread/start", "params": {"ephemeral": true, "threadSource": "subagent"}}),
    );
    adapter.observe_server_from(0, &json!({"id": 2, "result": {"cwd": "/tmp", "thread": {"id": "aux", "status": {"type": "active"}, "turns": [1]}}}));
    assert_eq!(adapter.state(), AgentState::Busy);
    adapter.forget_connection(0);
    assert_eq!(adapter.state(), AgentState::Unknown);
    adapter.observe_client_from(
        1,
        &json!({"id": 3, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(1, &json!({"id": 3, "result": {"cwd": "/tmp", "thread": {"id": "two", "status": {"type": "idle"}, "turns": [1]}}}));
    assert_eq!(adapter.state(), AgentState::Idle);
}

#[test]
fn lost_target_state_is_pruned_by_its_observer() {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client_from(
        0,
        &json!({"id": 1, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(0, &json!({"id": 1, "result": {"cwd": "/tmp", "thread": {"id": "one", "status": {"type": "idle"}, "turns": [1]}}}));
    adapter.forget_connection(0);
    adapter.observe_client_from(
        1,
        &json!({"id": 2, "method": "thread/start", "params": {"ephemeral": true, "threadSource": "subagent"}}),
    );
    adapter.observe_server_from(1, &json!({"id": 2, "result": {"cwd": "/tmp", "thread": {"id": "one", "status": {"type": "active"}, "turns": [1]}}}));
    assert_eq!(adapter.state(), AgentState::Unknown);
    adapter.forget_connection(1);
    adapter.observe_client_from(
        2,
        &json!({"id": 3, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(2, &json!({"id": 3, "result": {"cwd": "/tmp", "thread": {"id": "two", "status": {"type": "idle"}, "turns": [1]}}}));
    assert_eq!(adapter.state(), AgentState::Idle);
}

#[test]
fn observer_written_target_state_follows_the_target_connection() {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client_from(
        0,
        &json!({"id": 1, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(0, &json!({"id": 1, "result": {"cwd": "/tmp", "thread": {"id": "one", "status": {"type": "idle"}, "turns": [1]}}}));
    adapter.observe_server_from(
        1,
        &json!({"method": "turn/started", "params": {"threadId": "one"}}),
    );
    assert_eq!(adapter.state(), AgentState::Busy);
    adapter.forget_connection(1);
    adapter.observe_client_from(
        0,
        &json!({"id": 2, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(0, &json!({"id": 2, "result": {"cwd": "/tmp", "thread": {"id": "two", "status": {"type": "idle"}, "turns": [1]}}}));
    assert_eq!(adapter.state(), AgentState::Busy);
    adapter.forget_connection(0);
    assert_eq!(adapter.state(), AgentState::Unknown);
    adapter.observe_client_from(
        2,
        &json!({"id": 3, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(2, &json!({"id": 3, "result": {"cwd": "/tmp", "thread": {"id": "three", "status": {"type": "idle"}, "turns": [1]}}}));
    assert_eq!(adapter.state(), AgentState::Idle);
}

#[test]
fn closing_an_observer_connection_keeps_the_live_target_state() {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client_from(
        0,
        &json!({"id": 1, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(0, &json!({"id": 1, "result": {"cwd": "/tmp", "thread": {"id": "one", "status": {"type": "idle"}, "turns": [1]}}}));
    adapter.observe_server_from(
        1,
        &json!({"method": "thread/status/changed", "params": {"threadId": "one", "status": {"type": "idle"}}}),
    );
    adapter.forget_connection(1);
    assert_eq!(adapter.state(), AgentState::Idle);
    adapter.observe_server_from(
        0,
        &json!({"method": "turn/started", "params": {"threadId": "one"}}),
    );
    assert_eq!(adapter.state(), AgentState::Busy);
}

#[test]
fn target_lost_blocks_hibernation_after_state_relearned() {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client_from(
        0,
        &json!({"id": 1, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(0, &json!({"id": 1, "result": {"cwd": "/tmp", "thread": {"id": "one", "status": {"type": "idle"}, "turns": [1]}}}));
    adapter.forget_connection(0);
    adapter.observe_client_from(
        1,
        &json!({"id": 2, "method": "thread/start", "params": {"ephemeral": true, "threadSource": "subagent"}}),
    );
    adapter.observe_server_from(1, &json!({"id": 2, "result": {"cwd": "/tmp", "thread": {"id": "one", "status": {"type": "idle"}, "turns": [1]}}}));
    assert_eq!(adapter.resume_target().unwrap().session_id, "one");
    assert_eq!(adapter.state(), AgentState::Unknown);
}

#[test]
fn a_confirmed_target_on_another_connection_recovers_lost_target() {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client_from(
        0,
        &json!({"id": 1, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(0, &json!({"id": 1, "result": {"cwd": "/tmp", "thread": {"id": "one", "status": {"type": "idle"}, "turns": [1]}}}));
    adapter.forget_connection(0);
    assert_eq!(adapter.state(), AgentState::Unknown);
    adapter.observe_client_from(
        1,
        &json!({"id": 2, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(1, &json!({"id": 2, "result": {"cwd": "/tmp", "thread": {"id": "two", "status": {"type": "idle"}, "turns": [1]}}}));
    assert_eq!(adapter.resume_target().unwrap().session_id, "two");
    assert_eq!(adapter.state(), AgentState::Idle);
}

#[test]
fn duplicate_selection_ids_do_not_drift_the_pending_count() {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client_from(0, &json!({"id": 1, "method": "thread/start", "params": {}}));
    adapter.observe_client_from(0, &json!({"id": 1, "method": "thread/start", "params": {}}));
    adapter.observe_server_from(0, &json!({"id": 1, "result": {"cwd": "/tmp", "thread": {"id": "one", "status": {"type": "idle"}, "turns": [1]}}}));
    assert_eq!(adapter.state(), AgentState::Idle);
}

#[test]
fn forgetting_a_connection_drops_its_running_command() {
    let mut adapter = Codex::new(Vec::new());
    adapter.observe_client_from(
        0,
        &json!({"id": 1, "method": "thread/resume", "params": {}}),
    );
    adapter.observe_server_from(0, &json!({"id": 1, "result": {"cwd": "/tmp", "thread": {"id": "one", "status": {"type": "idle"}, "turns": [1]}}}));
    adapter.observe_server_from(1, &json!({"method": "item/started", "params": {"threadId": "one", "item": {"id": "cmd", "type": "commandExecution"}}}));
    assert_eq!(adapter.state(), AgentState::Busy);
    adapter.forget_connection(1);
    assert_eq!(adapter.state(), AgentState::Idle);
}
