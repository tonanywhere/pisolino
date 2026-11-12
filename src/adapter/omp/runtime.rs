use super::{
    protocol::{OmpDecoder, OmpRecord, MAX_RECORD_BYTES, OMP_PROTOCOL_VERSION},
    state::OmpState,
};
#[cfg(test)]
use crate::adapter::ResumeTarget;
use crate::{
    adapter::{AgentRuntime, AgentState, PollFd, ShutdownStatus},
    terminal, Result,
};
use serde_json::Value;
use std::{
    collections::VecDeque,
    ffi::OsString,
    io,
    os::{
        fd::AsRawFd,
        unix::net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    time::{Duration, Instant},
};
use tempfile::TempDir;

pub(super) const CONTROL_QUEUE_LIMIT: usize = 128 * 1024;
pub(super) const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
pub(super) const DISCONNECT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ShutdownPhase {
    Preparing,
    Ready,
    Committing,
}

#[derive(Clone, Debug)]
pub(super) struct PendingShutdown {
    request_id: String,
    session_id: String,
    session_file: Option<String>,
    cwd: PathBuf,
    identity: String,
    seq: u64,
    phase: ShutdownPhase,
    started: Instant,
}

#[derive(Debug)]
pub(super) struct OutboundRecord {
    bytes: Vec<u8>,
    offset: usize,
    record_type: &'static str,
    request_id: String,
}

pub struct OmpRuntime {
    _socket_directory: TempDir,
    _extension_directory: TempDir,
    listener: UnixListener,
    auth: String,
    persistent: Vec<OsString>,
    replayable: bool,
    state: OmpState,
    decoder: OmpDecoder,
    stream: Option<UnixStream>,
    child_pid: Option<u32>,
    fds: [PollFd; 2],
    fd_count: usize,
    outbound: VecDeque<OutboundRecord>,
    pending: Option<PendingShutdown>,
    accepted_request: Option<PendingShutdown>,
    accepted: bool,
    accepted_at: Option<Instant>,
    /// The connection failed after the client accepted shutdown; it is still exiting.
    accepted_lost: bool,
    lost: bool,
    lost_at: Option<Instant>,
    next_request_id: u64,
}

impl OmpRuntime {
    #[cfg(test)]
    fn resume_target(&self) -> Option<&ResumeTarget> {
        self.state.resume_target()
    }

    pub(super) fn new(
        socket_directory: TempDir,
        listener: UnixListener,
        extension_directory: TempDir,
        auth: String,
        persistent: Vec<OsString>,
        replayable: bool,
    ) -> Self {
        let mut runtime = Self {
            _socket_directory: socket_directory,
            _extension_directory: extension_directory,
            listener,
            persistent,
            replayable,
            state: OmpState::new(auth.clone()),
            decoder: OmpDecoder::new(),
            stream: None,
            child_pid: None,
            fds: [PollFd { fd: -1, events: 0 }; 2],
            fd_count: 0,
            outbound: VecDeque::new(),
            pending: None,
            accepted_request: None,
            accepted: false,
            accepted_at: None,
            accepted_lost: false,
            lost: false,
            lost_at: None,
            next_request_id: 0,
            auth,
        };
        runtime.refresh_fds();
        runtime
    }

    #[cfg(test)]
    pub(super) fn for_test(
        socket_directory: TempDir,
        listener: UnixListener,
        socket_path: PathBuf,
        auth: String,
    ) -> (Self, UnixStream) {
        let extension_directory = tempfile::tempdir().unwrap();
        let peer = UnixStream::connect(&socket_path).unwrap();
        (
            Self::new(
                socket_directory,
                listener,
                extension_directory,
                auth,
                Vec::new(),
                true,
            ),
            peer,
        )
    }

    fn refresh_fds(&mut self) {
        if let Some(stream) = &self.stream {
            self.fds[0] = PollFd {
                fd: stream.as_raw_fd(),
                events: libc::POLLIN
                    | if self.outbound.is_empty() {
                        0
                    } else {
                        libc::POLLOUT
                    },
            };
            self.fd_count = 1;
        } else {
            self.fds[0] = PollFd {
                fd: self.listener.as_raw_fd(),
                events: libc::POLLIN,
            };
            self.fd_count = 1;
        }
    }

    fn peer_pid(stream: &UnixStream) -> io::Result<u32> {
        #[cfg(target_os = "linux")]
        {
            let mut credentials = std::mem::MaybeUninit::<libc::ucred>::uninit();
            let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
            let result = unsafe {
                libc::getsockopt(
                    stream.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_PEERCRED,
                    credentials.as_mut_ptr().cast(),
                    &mut length,
                )
            };
            if result != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(unsafe { credentials.assume_init() }.pid as u32)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = stream;
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "OMP peer credentials are unsupported on this platform",
            ))
        }
    }

    fn lose_connection(&mut self) {
        self.stream = None;
        self.decoder = OmpDecoder::new();
        self.outbound.clear();
        self.lost = true;
        self.lost_at = Some(Instant::now());
        self.refresh_fds();
    }

    fn fail_closed(&mut self) {
        self.state.disconnect();
        self.stream = None;
        self.decoder = OmpDecoder::new();
        self.outbound.clear();
        self.pending = None;
        self.accepted_request = None;
        self.accepted_lost |= self.accepted;
        self.accepted = false;
        self.accepted_at = None;
        self.lost = true;
        self.lost_at = Some(Instant::now());
        self.refresh_fds();
    }
    fn accept(&mut self) {
        let Ok((stream, _)) = self.listener.accept() else {
            return;
        };
        let Some(child_pid) = self.child_pid else {
            return;
        };
        if Self::peer_pid(&stream).ok() != Some(child_pid) {
            return;
        }
        if stream.set_nonblocking(true).is_err() {
            return;
        }
        self.decoder = OmpDecoder::new();
        self.stream = Some(stream);
        self.lost = false;
        self.lost_at = None;
        self.refresh_fds();
    }

    fn outbound_len(&self) -> usize {
        self.outbound
            .iter()
            .map(|record| record.bytes.len().saturating_sub(record.offset))
            .sum()
    }

    fn queue(&mut self, record_type: &'static str, pending: &PendingShutdown) -> bool {
        let mut line = match serde_json::to_vec(&self.control(record_type, pending)) {
            Ok(line) => line,
            Err(_) => return false,
        };
        if line.len() + 1 > MAX_RECORD_BYTES
            || self.outbound_len().saturating_add(line.len() + 1) > CONTROL_QUEUE_LIMIT
        {
            return false;
        }
        line.push(b'\n');
        self.outbound.push_back(OutboundRecord {
            bytes: line,
            offset: 0,
            record_type,
            request_id: pending.request_id.clone(),
        });
        self.refresh_fds();
        true
    }

    fn control(&self, record_type: &str, pending: &PendingShutdown) -> Value {
        serde_json::json!({
            "version": OMP_PROTOCOL_VERSION,
            "type": record_type,
            "request_id": pending.request_id,
            "session_id": pending.session_id,
            "session_file": pending.session_file,
            "cwd": pending.cwd,
            "seq": pending.seq,
            "auth": self.auth,
        })
    }

    fn drop_unsent_commit(&mut self, request_id: &str) {
        self.outbound.retain(|record| {
            record.record_type != "commit_shutdown"
                || record.request_id != request_id
                || record.offset != 0
        });
    }

    fn flush(&mut self) -> bool {
        let Some(fd) = self.stream.as_ref().map(AsRawFd::as_raw_fd) else {
            return true;
        };
        let Some(record) = self.outbound.front_mut() else {
            return true;
        };
        let remaining = &record.bytes[record.offset..];
        match terminal::write(fd, remaining) {
            Ok(0) => true,
            Ok(written) => {
                record.offset += written;
                if record.offset == record.bytes.len() {
                    self.outbound.pop_front();
                }
                true
            }
            Err(_) => false,
        }
    }

    fn pending_identity_matches(record: &OmpRecord, pending: &PendingShutdown) -> bool {
        record.session_id.as_deref() == Some(pending.session_id.as_str())
            && record.session_file.as_deref() == pending.session_file.as_deref()
            && record.cwd.as_deref() == pending.cwd.to_str()
    }

    fn handle_record(&mut self, record: OmpRecord) {
        match record.record_type.as_deref() {
            Some("snapshot") => {
                let previous_identity = self.state.resume_identity().map(str::to_owned);
                if !self.state.observe(record) {
                    self.fail_closed();
                    return;
                }
                let current_identity = self.state.resume_identity().map(str::to_owned);
                if self.pending.is_some()
                    && (self.state.state() != AgentState::Idle
                        || previous_identity != current_identity)
                {
                    self.cancel_shutdown_inner();
                }
            }
            Some("ready") => {
                if record.version != Some(OMP_PROTOCOL_VERSION)
                    || record.auth.as_deref() != Some(self.auth.as_str())
                    || record.request_id.is_none()
                    || record.session_id.is_none()
                    || record.seq.is_none()
                {
                    self.fail_closed();
                    return;
                }
                let Some(pending) = self.pending.as_mut() else {
                    return;
                };
                if pending.phase != ShutdownPhase::Preparing
                    || record.request_id.as_deref() != Some(pending.request_id.as_str())
                    || !Self::pending_identity_matches(&record, pending)
                    || record.seq.is_none_or(|seq| seq < pending.seq)
                {
                    return;
                }
                pending.phase = ShutdownPhase::Ready;
            }
            Some("rejected") => {
                if record.version != Some(OMP_PROTOCOL_VERSION)
                    || record.auth.as_deref() != Some(self.auth.as_str())
                    || record.request_id.is_none()
                    || record.session_id.is_none()
                    || record.seq.is_none()
                {
                    self.fail_closed();
                    return;
                }
                let pending_matches = self.pending.as_ref().is_some_and(|pending| {
                    record.request_id.as_deref() == Some(pending.request_id.as_str())
                        && Self::pending_identity_matches(&record, pending)
                        && record.seq.is_none_or(|seq| seq >= pending.seq)
                });
                let accepted_matches = self.accepted_request.as_ref().is_some_and(|pending| {
                    record.request_id.as_deref() == Some(pending.request_id.as_str())
                        && Self::pending_identity_matches(&record, pending)
                        && record.seq.is_none_or(|seq| seq >= pending.seq)
                });
                if pending_matches {
                    self.pending = None;
                    self.state.disconnect();
                } else if accepted_matches {
                    self.accepted_request = None;
                    self.accepted = false;
                    self.accepted_at = None;
                }
            }
            Some("accepted") => {
                if record.version != Some(OMP_PROTOCOL_VERSION)
                    || record.auth.as_deref() != Some(self.auth.as_str())
                    || record.request_id.is_none()
                    || record.session_id.is_none()
                    || record.seq.is_none()
                {
                    self.fail_closed();
                    return;
                }
                let matches = self.pending.as_ref().is_some_and(|pending| {
                    pending.phase == ShutdownPhase::Committing
                        && record.request_id.as_deref() == Some(pending.request_id.as_str())
                        && Self::pending_identity_matches(&record, pending)
                        && record.seq.is_none_or(|seq| seq >= pending.seq)
                });
                if matches {
                    self.accepted_request = self.pending.take();
                    self.accepted = true;
                    self.accepted_at = Some(Instant::now());
                }
            }
            Some(_) => self.fail_closed(),
            None => self.fail_closed(),
        }
    }

    fn cancel_shutdown_inner(&mut self) {
        if let Some(pending) = self.pending.take() {
            self.drop_unsent_commit(&pending.request_id);
            if self.stream.is_some() {
                let _ = self.queue("cancel_shutdown", &pending);
            }
        }
        self.accepted_request = None;
        self.accepted = false;
        self.accepted_at = None;
        self.accepted_lost = false;
    }

    fn commit_shutdown(&mut self) {
        let Some(pending) = self.pending.as_ref().cloned() else {
            return;
        };
        if pending.phase != ShutdownPhase::Ready
            || !self.state.shutdown_eligible()
            || self.state.resume_identity() != Some(pending.identity.as_str())
        {
            self.cancel_shutdown_inner();
            return;
        }
        if !self.queue("commit_shutdown", &pending) {
            self.fail_closed();
            return;
        }
        if let Some(current) = self.pending.as_mut() {
            current.phase = ShutdownPhase::Committing;
        }
    }
}

impl AgentRuntime for OmpRuntime {
    fn pump(&mut self, _revents: &[i16]) -> Result<()> {
        if self.stream.is_none() {
            self.accept();
        }
        if self.stream.is_some() {
            if !self.flush() {
                self.fail_closed();
                return Ok(());
            }
            let mut buffer = [0u8; 16 * 1024];
            loop {
                let Some(stream) = self.stream.as_ref() else {
                    break;
                };
                match terminal::read(stream.as_raw_fd(), &mut buffer) {
                    Ok(Some(0)) => {
                        if !self.decoder.buffer.is_empty() {
                            self.fail_closed();
                        } else if self.accepted {
                            self.lose_connection();
                        } else {
                            self.state.transport_eof();
                            self.lose_connection();
                        }
                        break;
                    }
                    Ok(Some(size)) => {
                        let records = match self.decoder.push(&buffer[..size]) {
                            Ok(records) => records,
                            Err(_) => {
                                self.fail_closed();
                                break;
                            }
                        };
                        for record in records {
                            self.handle_record(record);
                        }
                    }
                    Ok(None) => break,
                    Err(_) => {
                        if self.accepted {
                            self.lose_connection();
                        } else {
                            self.fail_closed();
                        }
                        break;
                    }
                }
            }
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.started.elapsed() >= SHUTDOWN_TIMEOUT)
        {
            self.cancel_shutdown_inner();
            self.state.disconnect();
        }
        self.refresh_fds();
        Ok(())
    }

    fn request_shutdown(&mut self) -> Result<bool> {
        if !self.replayable || !self.state.shutdown_eligible() {
            return Ok(false);
        }
        let target = self
            .state
            .resume_target()
            .cloned()
            .ok_or("OMP idle state has no resume target")?;
        let identity = self
            .state
            .resume_identity()
            .ok_or("OMP idle state has no identity")?
            .to_owned();
        let expected = self
            .state
            .current_identity()
            .ok_or("OMP idle state has no full identity")?;
        let seq = self
            .state
            .snapshot_seq()
            .ok_or("OMP idle state has no sequence")?;
        self.next_request_id = self.next_request_id.saturating_add(1);
        let pending = PendingShutdown {
            request_id: format!("omp-{}", self.next_request_id),
            session_id: target.session_id,
            session_file: expected.session_file.clone(),
            cwd: expected.cwd.clone(),
            identity,
            seq,
            phase: ShutdownPhase::Preparing,
            started: Instant::now(),
        };
        if !self.queue("prepare_shutdown", &pending) {
            self.fail_closed();
            return Ok(false);
        }
        self.pending = Some(pending);
        Ok(true)
    }

    fn shutdown_status(&self) -> ShutdownStatus {
        if self.accepted {
            ShutdownStatus::Accepted
        } else if self.accepted_lost {
            ShutdownStatus::Requested
        } else if self.pending.is_some() {
            ShutdownStatus::Preparing
        } else {
            ShutdownStatus::Inactive
        }
    }

    fn cancel_shutdown(&mut self) {
        self.cancel_shutdown_inner();
    }

    fn shutdown_poll(&mut self, quiescent: bool) -> Result<Option<&'static [u8]>> {
        if self
            .accepted_at
            .is_some_and(|started| started.elapsed() >= SHUTDOWN_TIMEOUT)
        {
            self.fail_closed();
            return Err(
                "OMP did not exit normally within five seconds; automatic resume cancelled".into(),
            );
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.started.elapsed() >= SHUTDOWN_TIMEOUT)
        {
            self.cancel_shutdown_inner();
            self.state.disconnect();
        }
        if quiescent
            && self.state.state() == AgentState::Idle
            && self
                .pending
                .as_ref()
                .is_some_and(|pending| pending.phase == ShutdownPhase::Ready)
        {
            self.commit_shutdown();
        }
        Ok(None)
    }

    fn state(&self) -> AgentState {
        self.state.state()
    }

    fn resume_identity(&self) -> Option<&str> {
        self.state.resume_identity()
    }

    fn resume_args(&self) -> Result<Vec<OsString>> {
        let target = self
            .state
            .resume_target()
            .ok_or("no exact OMP resume target is available")?;
        if !self.replayable {
            return Err("OMP launch contains an ambiguous option; hibernation is disabled".into());
        }
        let mut args = vec!["--resume".into(), target.session_id.clone().into()];
        args.extend(self.persistent.iter().cloned());
        args.extend(["--cwd".into(), target.cwd.clone().into_os_string()]);
        Ok(args)
    }

    fn diagnostics(&self) -> String {
        format!(
            "OMP state={:?} connected={} pending={} accepted={}",
            self.state(),
            self.stream.is_some(),
            self.pending.is_some(),
            self.accepted
        )
    }

    fn disconnected(&self) -> bool {
        self.lost
    }

    fn disconnect_timed_out(&self) -> bool {
        self.lost_at
            .is_some_and(|at| at.elapsed() >= DISCONNECT_TIMEOUT)
    }

    fn fds(&self) -> &[PollFd] {
        &self.fds[..self.fd_count]
    }

    fn set_child_pid(&mut self, pid: u32) {
        self.child_pid = Some(pid);
    }
}

impl OmpRuntime {
    #[cfg(test)]
    fn observe_test(&mut self, record: OmpRecord) {
        self.handle_record(record);
    }
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
