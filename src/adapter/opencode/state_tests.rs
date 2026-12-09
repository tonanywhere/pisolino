use super::*;

fn snapshot(
    seq: u64,
    session_id: Option<&str>,
    saved_history: Option<bool>,
    busy: Option<bool>,
) -> OpencodeRecord {
    OpencodeRecord {
        version: Some(1),
        major: Some(1),
        record_type: Some("snapshot".into()),
        request_id: None,
        seq: Some(seq),
        token: Some("secret".into()),
        session_id: session_id.map(str::to_owned),
        cwd: Some("/tmp".into()),
        saved_history,
        busy,
    }
}

#[test]
fn saved_history_is_required_before_idle() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(false), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(!state.shutdown_eligible());

    state.observe(snapshot(2, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(
        state
            .resume_target()
            .map(|target| target.session_id.as_str()),
        Some("session")
    );
}

#[test]
fn a_busy_observation_is_busy_and_null_busy_is_unknown() {
    let mut busy = OpencodeState::new("secret".into());
    busy.observe(snapshot(1, Some("session"), Some(true), Some(true)));
    assert_eq!(busy.state(), AgentState::Busy);
    assert!(!busy.shutdown_eligible());

    let mut unknown = OpencodeState::new("secret".into());
    unknown.observe(snapshot(1, Some("session"), Some(true), None));
    assert_eq!(unknown.state(), AgentState::Unknown);
    assert!(unknown.resume_target().is_none());
    assert!(!unknown.shutdown_eligible());
}

#[test]
fn a_busy_snapshot_clears_the_target() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);

    state.observe(snapshot(2, Some("session"), Some(true), Some(true)));
    assert_eq!(state.state(), AgentState::Busy);
    assert!(state.resume_target().is_none());
    assert!(!state.shutdown_eligible());
    assert_eq!(state.snapshot_seq(), Some(2));
}

#[test]
fn idle_without_major_is_unknown() {
    let mut state = OpencodeState::new("secret".into());
    let mut record = snapshot(1, Some("session"), Some(true), Some(false));
    record.major = None;
    state.observe(record);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert!(!state.shutdown_eligible());
}

#[test]
fn second_reporter_with_other_major_is_unknown() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);

    let mut other = snapshot(2, Some("session"), Some(true), Some(false));
    other.major = Some(2);
    state.observe(other);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert!(!state.shutdown_eligible());

    state.observe(snapshot(3, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    state.observe(snapshot(4, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert!(!state.shutdown_eligible());
}

#[test]
fn wake_on_home_route_is_unknown() {
    let mut state = OpencodeState::new("secret".into());
    let mut confirmed = snapshot(1, Some("session"), Some(true), Some(false));
    confirmed.major = Some(2);
    state.observe(confirmed);
    assert_eq!(state.state(), AgentState::Idle);
    assert!(state.resume_target().is_some());

    let mut home = snapshot(2, None, Some(false), None);
    home.major = Some(2);
    state.observe(home);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert!(!state.shutdown_eligible());
}

#[test]
fn major_conflict_recovers_after_disconnect() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(state.major(), Some(1));

    let mut other = snapshot(2, Some("session"), Some(true), Some(false));
    other.major = Some(2);
    state.observe(other);
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.major(), None);

    state.disconnect();
    let mut recovered = snapshot(1, Some("session"), Some(true), Some(false));
    recovered.major = Some(2);
    state.observe(recovered);
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(state.major(), Some(2));
    assert_eq!(
        state
            .resume_target()
            .map(|target| target.session_id.as_str()),
        Some("session")
    );
}

#[test]
fn unknown_major_after_idle_is_unknown() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);

    let mut record = snapshot(2, Some("session"), Some(true), Some(false));
    record.major = Some(3);
    state.observe(record);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert!(!state.shutdown_eligible());
    assert_eq!(state.snapshot_seq(), Some(2));
    assert_eq!(state.major(), Some(1));
}

#[test]
fn a_first_unknown_major_is_unknown() {
    let mut state = OpencodeState::new("secret".into());
    let mut record = snapshot(1, Some("session"), Some(true), Some(false));
    record.major = Some(3);
    state.observe(record);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert!(!state.shutdown_eligible());
    assert_eq!(state.major(), None);
}

#[test]
fn busy_during_a_major_conflict_stays_unknown() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    let mut conflict = snapshot(2, Some("session"), Some(true), Some(false));
    conflict.major = Some(2);
    state.observe(conflict);
    assert_eq!(state.state(), AgentState::Unknown);

    let mut busy = snapshot(3, Some("session"), Some(true), Some(true));
    busy.major = Some(1);
    state.observe(busy);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert!(!state.shutdown_eligible());

    let mut busy = snapshot(4, Some("session"), Some(true), Some(true));
    busy.major = Some(1);
    state.observe(busy);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert!(!state.shutdown_eligible());
}

#[test]
fn empty_expected_token_revokes() {
    let mut state = OpencodeState::new(String::new());
    let mut record = snapshot(1, Some("session"), Some(true), Some(false));
    record.token = Some(String::new());
    state.observe(record);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert_eq!(state.snapshot_seq(), None);
}

#[test]
fn bad_seq_ends_a_major_conflict() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);

    let mut conflict = snapshot(2, Some("session"), Some(true), Some(false));
    conflict.major = Some(2);
    state.observe(conflict);
    assert_eq!(state.state(), AgentState::Unknown);

    let mut bad = snapshot(3, Some("session"), Some(true), Some(false));
    bad.seq = None;
    state.observe(bad);
    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.snapshot_seq(), None);

    let mut recovered = snapshot(1, Some("session"), Some(true), Some(false));
    recovered.major = Some(2);
    state.observe(recovered);
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(state.major(), Some(2));
}

#[test]
fn missing_cwd_revokes() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);

    let mut record = snapshot(2, Some("session"), Some(true), Some(false));
    record.cwd = None;
    state.observe(record);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert_eq!(state.snapshot_seq(), None);
}

#[test]
fn cwd_only_identity_change_requires_confirmation() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);

    let mut moved = snapshot(2, Some("session"), Some(true), Some(false));
    moved.cwd = Some("/tmp/other".into());
    state.observe(moved);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    let mut confirmed = snapshot(3, Some("session"), Some(true), Some(false));
    confirmed.cwd = Some("/tmp/other".into());
    state.observe(confirmed);
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(
        state.resume_target().map(|target| target.cwd.as_path()),
        Some(std::path::Path::new("/tmp/other"))
    );
}

#[test]
fn transport_eof_after_an_identity_switch_leaves_no_target() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("old"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);

    state.observe(snapshot(2, Some("new"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    state.transport_eof();
    assert!(state.resume_target().is_none());
    assert!(!state.shutdown_eligible());
}

#[test]
fn missing_or_decreasing_seq_revokes() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);

    let mut missing = snapshot(2, Some("session"), Some(true), Some(false));
    missing.seq = None;
    state.observe(missing);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert_eq!(state.snapshot_seq(), None);

    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);
    state.observe(snapshot(0, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
}

#[test]
fn switching_identity_revokes_the_old_resume_target_until_reconfirmed() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("old"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);

    state.observe(snapshot(2, Some("new"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    state.observe(snapshot(3, Some("new"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(
        state
            .resume_target()
            .map(|target| target.session_id.as_str()),
        Some("new")
    );
}

#[test]
fn null_session_id_clears_target_without_revoking() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);
    assert!(state.resume_target().is_some());

    state.observe(snapshot(2, None, Some(false), None));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert_eq!(state.snapshot_seq(), Some(2));

    state.observe(snapshot(3, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    state.observe(snapshot(4, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(
        state
            .resume_target()
            .map(|target| target.session_id.as_str()),
        Some("session")
    );
}

#[test]
fn empty_session_id_revokes() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);

    state.observe(snapshot(2, Some(""), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert_eq!(state.snapshot_seq(), None);
}

#[test]
fn invalid_records_revoke_idle_eligibility() {
    for mutate in [
        |record: &mut OpencodeRecord| record.version = Some(2),
        |record: &mut OpencodeRecord| record.token = Some("wrong".into()),
        |record: &mut OpencodeRecord| record.cwd = Some(String::new()),
        |record: &mut OpencodeRecord| record.record_type = Some("ready".into()),
    ] {
        let mut state = OpencodeState::new("secret".into());
        state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
        assert_eq!(state.state(), AgentState::Idle);

        let mut invalid = snapshot(2, Some("session"), Some(true), Some(false));
        mutate(&mut invalid);
        state.observe(invalid);
        assert_eq!(state.state(), AgentState::Unknown);
        assert!(state.resume_target().is_none());
        assert_eq!(state.snapshot_seq(), None);
    }

    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
}

#[test]
fn transport_eof_retains_a_confirmed_target_without_idle_eligibility() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    state.transport_eof();
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(!state.shutdown_eligible());
    assert_eq!(
        state
            .resume_target()
            .map(|target| target.session_id.as_str()),
        Some("session")
    );
}
