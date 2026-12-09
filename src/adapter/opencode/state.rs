use super::protocol::{OpencodeRecord, OPENCODE_PROTOCOL_VERSION};
use crate::adapter::{AgentState, ResumeTarget};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OpencodeIdentity {
    pub(super) session_id: String,
    pub(super) cwd: PathBuf,
}

pub(crate) struct OpencodeState {
    expected_token: String,
    last_seq: Option<u64>,
    major: Option<u64>,
    major_conflict: bool,
    identity: Option<OpencodeIdentity>,
    identity_key: Option<String>,
    target: Option<ResumeTarget>,
    agent_state: AgentState,
    connected: bool,
    identity_needs_confirmation: bool,
}

impl OpencodeState {
    pub(crate) fn new(expected_token: String) -> Self {
        Self {
            expected_token,
            last_seq: None,
            major: None,
            major_conflict: false,
            identity: None,
            identity_key: None,
            target: None,
            agent_state: AgentState::Unknown,
            connected: false,
            identity_needs_confirmation: false,
        }
    }

    fn clear_state(&mut self) {
        self.agent_state = AgentState::Unknown;
        self.target = None;
    }

    fn revoke(&mut self) {
        self.clear_state();
        self.connected = false;
        self.last_seq = None;
        self.major = None;
        self.major_conflict = false;
        self.identity = None;
        self.identity_key = None;
        self.identity_needs_confirmation = false;
    }

    pub(super) fn transport_eof(&mut self) {
        self.agent_state = AgentState::Unknown;
        self.connected = false;
    }

    pub(crate) fn observe(&mut self, record: OpencodeRecord) -> bool {
        let Some(seq) = record.seq else {
            self.revoke();
            return false;
        };
        if record.version != Some(OPENCODE_PROTOCOL_VERSION)
            || record.record_type.as_deref() != Some("snapshot")
            || self.expected_token.is_empty()
            || record.token.as_deref() != Some(self.expected_token.as_str())
            || record.session_id.as_deref() == Some("")
            || record.cwd.as_deref().is_none_or(str::is_empty)
            || self.last_seq.is_some_and(|previous| seq <= previous)
        {
            self.revoke();
            return false;
        }
        self.last_seq = Some(seq);
        self.connected = true;
        let Some(major @ (1 | 2)) = record.major else {
            self.clear_state();
            return true;
        };
        if self.major_conflict || self.major.is_some_and(|previous| previous != major) {
            self.major_conflict = true;
            self.clear_state();
            self.identity = None;
            self.identity_key = None;
            self.identity_needs_confirmation = false;
            return true;
        }
        self.major = Some(major);
        let Some(session_id) = record.session_id else {
            self.identity = None;
            self.identity_key = None;
            self.identity_needs_confirmation = false;
            self.clear_state();
            return true;
        };
        let cwd = PathBuf::from(record.cwd.expect("validated cwd"));
        let identity = OpencodeIdentity {
            session_id: session_id.clone(),
            cwd: cwd.clone(),
        };
        if self.identity.as_ref() != Some(&identity) {
            let had_identity = self.identity.is_some();
            self.identity = Some(identity);
            self.identity_key = Some(format!("{session_id}\u{0}{}", cwd.display()));
            self.clear_state();
            self.identity_needs_confirmation = had_identity || self.last_seq != Some(1);
            if self.identity_needs_confirmation {
                return true;
            }
        } else if self.identity_needs_confirmation {
            self.identity_needs_confirmation = false;
        }

        if record.saved_history != Some(true) {
            self.clear_state();
            return true;
        }
        if record.busy == Some(true) {
            self.agent_state = AgentState::Busy;
            self.target = None;
            return true;
        }
        if record.busy.is_none() {
            self.clear_state();
            return true;
        }
        self.agent_state = AgentState::Idle;
        self.target = Some(ResumeTarget { session_id, cwd });
        true
    }

    pub(crate) fn state(&self) -> AgentState {
        self.agent_state
    }

    pub(crate) fn resume_target(&self) -> Option<&ResumeTarget> {
        self.target.as_ref()
    }

    pub(super) fn snapshot_seq(&self) -> Option<u64> {
        self.last_seq
    }

    pub(super) fn major(&self) -> Option<u64> {
        if self.major_conflict {
            return None;
        }
        self.major
    }

    pub(super) fn resume_target_id(&self) -> Option<&str> {
        self.target.as_ref().and(self.identity_key.as_deref())
    }

    pub(super) fn current_identity(&self) -> Option<&OpencodeIdentity> {
        self.identity.as_ref()
    }

    pub(crate) fn shutdown_eligible(&self) -> bool {
        self.connected && self.agent_state == AgentState::Idle && self.target.is_some()
    }

    pub(crate) fn disconnect(&mut self) {
        self.revoke();
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
