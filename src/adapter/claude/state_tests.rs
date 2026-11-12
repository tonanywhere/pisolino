use super::*;
use crate::adapter::claude::tests::record;
use serde_json::json;

fn state() -> ClaudeState {
    ClaudeState::new("secret".into(), PathBuf::from("/work"))
}

fn started(session_id: &str) -> ClaudeState {
    let mut state = state();
    state.observe(&record(
        "SessionStart",
        session_id,
        json!({"source": "startup"}),
    ));
    state
}

fn completed(session_id: &str) -> ClaudeState {
    let mut state = started(session_id);
    state.observe(&record(
        "UserPromptSubmit",
        session_id,
        json!({"prompt_id": "p1"}),
    ));
    state.observe(&record(
        "Stop",
        session_id,
        json!({"prompt_id": "p1", "background_tasks": 0, "session_crons": 0}),
    ));
    state
}

#[test]
fn startup_without_a_turn_is_unknown() {
    let state = started("s");
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn stop_with_empty_arrays_is_idle_and_targets_the_launch_cwd() {
    let state = completed("s");
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(
        state.resume_target(),
        Some(&ResumeTarget {
            session_id: "s".into(),
            cwd: PathBuf::from("/work"),
        })
    );
}

#[test]
fn prompt_after_idle_is_busy_and_clears_the_target() {
    let mut state = completed("s");
    state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p2"})));
    assert_eq!(state.state(), AgentState::Busy);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn stop_blocks_on_background_tasks_and_on_missing_arrays() {
    for extra in [
        json!({"prompt_id": "p1", "background_tasks": 1, "session_crons": []}),
        json!({"prompt_id": "p1"}),
    ] {
        let mut state = started("s");
        state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p1"})));
        state.observe(&record("Stop", "s", extra));
        assert_eq!(state.state(), AgentState::Busy);
        assert_eq!(state.resume_target(), None);
    }
}

#[test]
fn stop_or_failure_for_another_prompt_never_ends_the_active_turn() {
    let mut state = completed("s");
    state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p2"})));
    state.observe(&record(
        "Stop",
        "s",
        json!({"prompt_id": "p1", "background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(state.state(), AgentState::Busy);
    assert_eq!(state.resume_target(), None);
    state.observe(&record(
        "Stop",
        "s",
        json!({"background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(state.state(), AgentState::Busy);
    state.observe(&record("StopFailure", "s", json!({"prompt_id": "p1"})));
    assert_eq!(state.state(), AgentState::Busy);

    let mut fresh = started("s");
    fresh.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p2"})));
    fresh.observe(&record("StopFailure", "s", json!({"prompt_id": "p2"})));
    assert_eq!(fresh.state(), AgentState::Unknown);
    fresh.observe(&record(
        "Stop",
        "s",
        json!({"prompt_id": "p2", "background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(fresh.state(), AgentState::Idle);
}

#[test]
fn a_failed_turn_never_keeps_saved_history() {
    let mut state = completed("s");
    state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p2"})));
    state.observe(&record("StopFailure", "s", json!({"prompt_id": "p2"})));
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn a_payload_without_prompt_ids_never_ends_a_turn() {
    let mut state = started("s");
    state.observe(&record("UserPromptSubmit", "s", json!({})));
    assert_eq!(state.state(), AgentState::Busy);
    state.observe(&record(
        "Stop",
        "s",
        json!({"background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(state.state(), AgentState::Busy);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn resume_session_start_is_idle() {
    let mut state = state();
    state.observe(&record("SessionStart", "s", json!({"source": "resume"})));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(state.resume_identity(), Some("s"));
}

#[test]
fn compact_session_start_keeps_a_busy_turn_busy() {
    let mut state = started("s");
    state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p1"})));
    state.observe(&record("SessionStart", "s", json!({"source": "compact"})));
    assert_eq!(state.state(), AgentState::Busy);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn foreign_session_events_never_replace_the_target() {
    let mut state = completed("s");
    for event in [
        "SessionStart",
        "UserPromptSubmit",
        "Stop",
        "StopFailure",
        "SessionEnd",
    ] {
        state.observe(&record(event, "other", json!({"prompt_id": "p9"})));
    }
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(state.resume_identity(), Some("s"));
    assert_eq!(
        state.resume_target(),
        Some(&ResumeTarget {
            session_id: "s".into(),
            cwd: PathBuf::from("/work"),
        })
    );
}

#[test]
fn a_fork_during_a_live_turn_is_ignored() {
    let mut state = completed("s");
    state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p2"})));
    state.observe(&record("SessionStart", "forked", json!({"source": "fork"})));
    assert_eq!(state.state(), AgentState::Busy);
    assert_eq!(state.resume_identity(), None);
}

#[test]
fn a_new_prompt_invalidates_previous_saved_history() {
    let mut state = completed("s");
    state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p2"})));
    state.observe(&record(
        "Notification",
        "s",
        json!({"notification_type": "idle_prompt", "prompt_id": "p2"}),
    ));
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn a_fork_session_start_switches_a_confirmed_target() {
    let mut state = completed("s");
    state.observe(&record("SessionStart", "forked", json!({"source": "fork"})));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(state.resume_identity(), Some("forked"));
}

#[test]
fn a_cleared_session_readopts_on_the_next_event() {
    let mut state = completed("old");
    state.observe(&record("SessionEnd", "old", json!({"reason": "clear"})));
    assert_eq!(state.state(), AgentState::Unknown);
    // A late event from the old session must not adopt an identity.
    state.observe(&record("Stop", "old", json!({"prompt_id": "p1"})));
    assert_eq!(state.resume_identity(), None);
    state.observe(&record(
        "UserPromptSubmit",
        "new",
        json!({"prompt_id": "p2"}),
    ));
    assert_eq!(state.state(), AgentState::Busy);
    state.observe(&record(
        "Stop",
        "new",
        json!({"prompt_id": "p2", "background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(state.resume_identity(), Some("new"));
}

#[test]
fn session_end_clear_drops_the_target_but_a_normal_end_keeps_it() {
    let mut state = completed("s");
    let target = state.resume_target().cloned();
    state.observe(&record(
        "SessionEnd",
        "s",
        json!({"reason": "prompt_input_exit"}),
    ));
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), target.as_ref());

    let mut state = completed("s");
    state.observe(&record("SessionEnd", "s", json!({"reason": "clear"})));
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn idle_prompt_ends_only_the_turn_it_names() {
    let mut state = started("s");
    state.observe(&record("UserPromptSubmit", "s", json!({"prompt_id": "p1"})));
    state.observe(&record(
        "Notification",
        "s",
        json!({"notification_type": "idle_prompt", "prompt_id": "stale"}),
    ));
    assert_eq!(state.state(), AgentState::Busy);
    state.observe(&record(
        "Notification",
        "s",
        json!({"notification_type": "idle_prompt", "prompt_id": "p1"}),
    ));
    // The notification ends the turn but never proves saved history.
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);

    // After a real Stop it changes nothing: the turn is already saved.
    let mut state = completed("s");
    state.observe(&record(
        "Notification",
        "s",
        json!({"notification_type": "idle_prompt", "prompt_id": "p1"}),
    ));
    assert_eq!(state.state(), AgentState::Idle);
}

#[test]
fn idle_prompt_without_a_prompt_never_proves_saved_history() {
    let mut state = started("s");
    state.observe(&record(
        "Notification",
        "s",
        json!({"notification_type": "idle_prompt"}),
    ));
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);

    // A resumed session is already idle; an unprompted notification keeps it.
    let mut resumed = ClaudeState::new("secret".into(), PathBuf::from("/work"));
    resumed.observe(&record("SessionStart", "s", json!({"source": "resume"})));
    resumed.observe(&record(
        "Notification",
        "s",
        json!({"notification_type": "idle_prompt"}),
    ));
    assert_eq!(resumed.state(), AgentState::Idle);
}

#[test]
fn records_with_the_wrong_auth_or_version_change_nothing() {
    let mut state = completed("s");
    let stale = json!({
        "version": 2,
        "auth": "secret",
        "event": "UserPromptSubmit",
        "session_id": "s",
    });
    state.observe(serde_json::to_vec(&stale).unwrap().as_slice());
    let forged = json!({
        "version": 1,
        "auth": "other",
        "event": "UserPromptSubmit",
        "session_id": "s",
    });
    state.observe(serde_json::to_vec(&forged).unwrap().as_slice());
    assert_eq!(state.state(), AgentState::Idle);
}

#[test]
fn stop_without_a_prompt_or_session_start_proves_no_saved_history() {
    let mut fresh = started("s");
    fresh.observe(&record(
        "Stop",
        "s",
        json!({"background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(fresh.state(), AgentState::Unknown);
    assert_eq!(fresh.resume_target(), None);

    let mut orphan = state();
    orphan.observe(&record(
        "Stop",
        "s",
        json!({"background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(orphan.state(), AgentState::Unknown);
    assert_eq!(orphan.resume_target(), None);
}

#[test]
fn clear_after_a_completed_turn_never_restores_history_from_a_spurious_stop() {
    let mut state = completed("s");
    state.observe(&record("SessionEnd", "s", json!({"reason": "clear"})));
    state.observe(&record("SessionStart", "s", json!({"source": "clear"})));
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);
    state.observe(&record(
        "Stop",
        "s",
        json!({"background_tasks": 0, "session_crons": 0}),
    ));
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), None);
}

#[test]
fn resume_switch_marks_the_new_identity_idle() {
    let mut state = completed("old");
    state.observe(&record("SessionEnd", "old", json!({"reason": "resume"})));
    state.observe(&record("SessionStart", "new", json!({"source": "resume"})));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(state.resume_identity(), Some("new"));
    assert_eq!(state.resume_target().unwrap().cwd, PathBuf::from("/work"));
}
