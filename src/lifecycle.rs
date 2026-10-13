use crate::adapter::AgentState;
use std::time::{Duration, Instant};

pub struct IdleTimer {
    timeout: Duration,
    deadline: Option<Instant>,
    selection: Option<String>,
    state: AgentState,
}

impl IdleTimer {
    pub fn new(timeout: Duration) -> Self {
        Self {
            timeout,
            deadline: None,
            selection: None,
            state: AgentState::Unknown,
        }
    }
    pub fn update(&mut self, state: AgentState, selection: Option<&str>, now: Instant) {
        if state != AgentState::Idle || selection.is_none() || self.timeout.is_zero() {
            self.deadline = None;
        } else if self.state != state
            || self.selection.as_deref() != selection
            || self.deadline.is_none()
        {
            self.deadline = Some(now + self.timeout);
        }
        self.state = state;
        self.selection = selection.map(str::to_owned);
    }
    pub fn input(&mut self, now: Instant) {
        if self.deadline.is_some() {
            self.deadline = Some(now + self.timeout);
        }
    }
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }
    pub fn expired(&self, now: Instant) -> bool {
        self.deadline.is_some_and(|deadline| now >= deadline)
    }
}
