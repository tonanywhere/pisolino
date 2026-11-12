use crate::adapter::{AgentState, ShutdownStatus};
use std::{
    collections::VecDeque,
    ops::Range,
    time::{Duration, Instant},
};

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

/// Supervisor-side hibernation state: the client input queue, the input held
/// for the wake, and the runtime's last reported shutdown status.
#[derive(Default)]
// Task 3 wires this into the supervisor and removes the allow.
#[allow(dead_code)]
pub struct Hibernation {
    bytes: VecDeque<u8>,
    shutdown_ranges: VecDeque<Range<usize>>,
    /// The hibernate request reached the client, so the client is already
    /// acting on it and later input cannot revoke the request.
    shutdown_delivered: bool,
    wake_input: Vec<u8>,
    status: ShutdownStatus,
}

#[allow(dead_code)]
impl Hibernation {
    /// Record the runtime's status and move queued input accordingly.
    pub fn observe(&mut self, status: ShutdownStatus) {
        let previous = self.status;
        self.status = status;
        match status {
            ShutdownStatus::Accepted => {
                self.cancel_shutdown_bytes();
                self.wake_input.extend(self.bytes.drain(..));
            }
            ShutdownStatus::Inactive if previous == ShutdownStatus::Accepted => {
                let queued = std::mem::take(&mut self.bytes);
                self.bytes.extend(self.wake_input.drain(..));
                self.bytes.extend(queued);
            }
            _ => {}
        }
    }

    /// Queue user input. `true` means the caller must call `runtime.cancel_shutdown()`.
    pub fn user_input(&mut self, bytes: &[u8]) -> bool {
        let cancel = matches!(
            self.status,
            ShutdownStatus::Preparing | ShutdownStatus::Requested
        ) && !self.shutdown_delivered;
        if cancel {
            self.cancel_shutdown_bytes();
            self.status = ShutdownStatus::Inactive;
        }
        if self.accepted() && bytes.contains(&3) {
            self.wake_input.extend(bytes);
        } else {
            self.bytes.extend(bytes);
        }
        cancel
    }

    /// Queue bytes that ask the client to exit.
    pub fn shutdown_input(&mut self, bytes: &[u8]) {
        let start = self.bytes.len();
        self.bytes.extend(bytes);
        if !bytes.is_empty() {
            self.shutdown_ranges.push_back(start..start + bytes.len());
        }
    }

    /// Next bytes to write to the client PTY.
    pub fn pending(&self) -> &[u8] {
        self.bytes.as_slices().0
    }

    /// Report that `count` bytes of `pending()` were written.
    pub fn wrote(&mut self, count: usize) {
        self.bytes.drain(..count);
        self.consume(count);
    }

    /// Bytes held in the client queue plus the wake input (for the queue limit).
    pub fn queued(&self) -> usize {
        self.bytes.len() + self.wake_input.len()
    }

    pub fn active(&self) -> bool {
        self.status != ShutdownStatus::Inactive
    }

    pub fn accepted(&self) -> bool {
        self.status == ShutdownStatus::Accepted
    }

    pub fn exit_is_hibernation(&self) -> bool {
        matches!(
            self.status,
            ShutdownStatus::Requested | ShutdownStatus::Accepted
        )
    }

    pub fn into_wake_input(self) -> Vec<u8> {
        self.wake_input
    }

    fn consume(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        if self
            .shutdown_ranges
            .iter()
            .any(|range| range.end != 0 && range.start < count)
        {
            self.shutdown_delivered = true;
        }
        for range in &mut self.shutdown_ranges {
            if range.end == 0 {
                continue;
            }
            if count >= range.end {
                range.start = 0;
                range.end = 0;
            } else if count > range.start {
                range.start = 0;
                range.end -= count;
            } else {
                range.start -= count;
                range.end -= count;
            }
        }
        while self
            .shutdown_ranges
            .front()
            .is_some_and(|range| range.end == 0)
        {
            self.shutdown_ranges.pop_front();
        }
    }

    fn cancel_shutdown_bytes(&mut self) {
        self.shutdown_delivered = false;
        if self.shutdown_ranges.is_empty() {
            return;
        }
        let ranges = &self.shutdown_ranges;
        let mut kept = VecDeque::with_capacity(self.bytes.len());
        for (offset, byte) in self.bytes.drain(..).enumerate() {
            if !ranges.iter().any(|range| range.contains(&offset)) {
                kept.push_back(byte);
            }
        }
        self.bytes = kept;
        self.shutdown_ranges.clear();
    }
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod tests;
