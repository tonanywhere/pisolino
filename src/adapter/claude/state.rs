use super::reporter::{HOOK_EVENTS, PROTOCOL_VERSION};
use crate::adapter::{AgentState, ResumeTarget};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub(super) struct Identity {
    pub(super) session_id: String,
    pub(super) transcript_path: Option<PathBuf>,
}

pub(crate) struct ClaudeState {
    expected_token: String,
    launch_cwd: PathBuf,
    pub(super) identity: Option<Identity>,
    pub(super) turn_active: bool,
    pub(super) completed_turn: bool,
    pub(super) background_blocked: bool,
    pub(super) ended: bool,
    last_prompt_id: Option<String>,
    target: Option<ResumeTarget>,
}

impl ClaudeState {
    pub(crate) fn new(expected_token: String, launch_cwd: PathBuf) -> Self {
        Self {
            expected_token,
            launch_cwd,
            identity: None,
            turn_active: false,
            completed_turn: false,
            background_blocked: false,
            ended: false,
            last_prompt_id: None,
            target: None,
        }
    }

    fn reset_flags(&mut self) {
        self.turn_active = false;
        self.completed_turn = false;
        self.background_blocked = false;
        self.ended = false;
        self.last_prompt_id = None;
    }

    fn prompt_matches(&self, prompt_id: Option<&str>) -> bool {
        matches!(
            (prompt_id, self.last_prompt_id.as_deref()),
            (Some(current), Some(last)) if current == last
        )
    }

    pub(crate) fn observe(&mut self, datagram: &[u8]) {
        let Ok(value) = serde_json::from_slice::<Value>(datagram) else {
            return;
        };
        let Some(object) = value.as_object() else {
            return;
        };
        if object.get("version").and_then(Value::as_u64) != Some(PROTOCOL_VERSION) {
            return;
        }
        if object.get("auth").and_then(Value::as_str) != Some(self.expected_token.as_str()) {
            return;
        }
        let Some(session_id) = object
            .get("session_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        else {
            return;
        };
        let Some(event) = object.get("event").and_then(Value::as_str) else {
            return;
        };
        if !HOOK_EVENTS.contains(&event) {
            return;
        }
        let source = object.get("source").and_then(Value::as_str);
        let reason = object.get("reason").and_then(Value::as_str);
        let prompt_id = object.get("prompt_id").and_then(Value::as_str);

        if self
            .identity
            .as_ref()
            .map(|identity| identity.session_id.as_str())
            != Some(session_id)
        {
            let fork_switch =
                event == "SessionStart" && source == Some("fork") && !self.turn_active;
            let may_adopt =
                self.identity.is_none() && matches!(event, "SessionStart" | "UserPromptSubmit");
            if !fork_switch && !may_adopt {
                return;
            }
            self.reset_flags();
            self.identity = Some(Identity {
                session_id: session_id.to_owned(),
                transcript_path: object
                    .get("transcript_path")
                    .and_then(Value::as_str)
                    .map(PathBuf::from),
            });
        }

        let mut ended_without_session_start = false;
        match event {
            "SessionStart" => {
                if source != Some("compact") && !self.turn_active {
                    self.reset_flags();
                    self.completed_turn = matches!(source, Some("resume") | Some("fork"));
                }
            }
            "UserPromptSubmit" => {
                self.turn_active = true;
                self.completed_turn = false;
                self.background_blocked = false;
                self.last_prompt_id = prompt_id.map(str::to_owned);
            }
            "Stop" => {
                if self.prompt_matches(prompt_id) {
                    self.turn_active = false;
                    self.completed_turn = true;
                    let background = object.get("background_tasks").and_then(Value::as_u64);
                    let crons = object.get("session_crons").and_then(Value::as_u64);
                    self.background_blocked = background != Some(0) || crons != Some(0);
                }
            }
            "StopFailure" => {
                if self.prompt_matches(prompt_id) {
                    self.turn_active = false;
                    self.completed_turn = false;
                }
            }
            "Notification" => {
                if object.get("notification_type").and_then(Value::as_str) == Some("idle_prompt")
                    && self.last_prompt_id.is_some()
                    && prompt_id == self.last_prompt_id.as_deref()
                {
                    self.turn_active = false;
                }
            }
            "SessionEnd" => {
                if matches!(reason, Some("clear") | Some("resume")) {
                    self.identity = None;
                    self.reset_flags();
                    self.target = None;
                } else {
                    self.ended = true;
                    ended_without_session_start = true;
                }
            }
            _ => return,
        }

        if !ended_without_session_start {
            self.target = if self.state() == AgentState::Idle {
                self.identity.as_ref().map(|identity| ResumeTarget {
                    session_id: identity.session_id.clone(),
                    cwd: self.launch_cwd.clone(),
                })
            } else {
                None
            };
        }
    }

    pub(crate) fn state(&self) -> AgentState {
        if self.ended || self.identity.is_none() {
            AgentState::Unknown
        } else if self.turn_active {
            AgentState::Busy
        } else if !self.completed_turn {
            AgentState::Unknown
        } else if self.background_blocked {
            AgentState::Busy
        } else {
            AgentState::Idle
        }
    }

    pub(crate) fn resume_target(&self) -> Option<&ResumeTarget> {
        self.target.as_ref()
    }

    pub(crate) fn resume_target_id(&self) -> Option<&str> {
        self.target
            .as_ref()
            .map(|target| target.session_id.as_str())
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
