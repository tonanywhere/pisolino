use super::{
    AgentDriver, AgentRuntime, AgentState, ManagedLaunch, PollFd, ResumeTarget, ShutdownAction,
};
use crate::{terminal, Result};
use serde_json::Value;
use std::{
    collections::VecDeque,
    ffi::{OsStr, OsString},
    io::{self, Read},
    os::{
        fd::AsRawFd,
        unix::net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    time::{Duration, Instant},
};
use tempfile::TempDir;

const MAX_RECORD_BYTES: usize = 64 * 1024;
const OMP_PROTOCOL_VERSION: u64 = 1;

#[derive(Debug)]
pub(crate) struct OmpRecord {
    version: Option<u64>,
    record_type: Option<String>,
    request_id: Option<String>,
    seq: Option<u64>,
    auth: Option<String>,
    session_id: Option<String>,
    session_file: Option<String>,
    cwd: Option<String>,
    saved_history: Option<bool>,
    busy: Option<bool>,
    queued_messages: Option<u64>,
    running_jobs: Option<u64>,
    running_subagents: Option<u64>,
    pending_deliveries: Option<u64>,
}

impl OmpRecord {
    fn from_value(value: Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or_else(|| "OMP lifecycle record must be a JSON object".to_string())?;
        let string = |name: &str| object.get(name).and_then(Value::as_str).map(str::to_owned);
        let boolean = |name: &str| {
            object.get(name).and_then(|value| {
                if value.is_null() {
                    None
                } else {
                    value.as_bool()
                }
            })
        };
        let count = |name: &str| {
            object.get(name).and_then(|value| {
                if value.is_null() {
                    None
                } else {
                    value.as_u64()
                }
            })
        };
        Ok(Self {
            version: count("version"),
            record_type: string("type"),
            request_id: string("request_id"),
            seq: count("seq"),
            auth: string("auth"),
            session_id: string("session_id"),
            session_file: string("session_file"),
            cwd: string("cwd"),
            saved_history: boolean("saved_history"),
            busy: boolean("busy"),
            queued_messages: count("queued_messages"),
            running_jobs: count("running_jobs"),
            running_subagents: count("running_subagents"),
            pending_deliveries: count("pending_deliveries"),
        })
    }
}

struct OmpDecoder {
    buffer: Vec<u8>,
    failed: bool,
}

impl OmpDecoder {
    fn new() -> Self {
        Self {
            buffer: Vec::new(),
            failed: false,
        }
    }

    fn push(&mut self, bytes: &[u8]) -> Result<Vec<OmpRecord>> {
        if self.failed {
            return Err("OMP lifecycle decoder is closed after an invalid record".into());
        }
        let mut records = Vec::new();
        let mut offset = 0;
        while offset < bytes.len() {
            let line_end = bytes[offset..]
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(bytes.len(), |relative| offset + relative);
            let line = &bytes[offset..line_end];
            if self.buffer.len() + line.len() > MAX_RECORD_BYTES {
                self.failed = true;
                return Err("OMP lifecycle record exceeds 64 KiB".into());
            }
            self.buffer.extend_from_slice(line);
            if line_end < bytes.len() {
                if self.buffer.last() == Some(&b'\r') {
                    self.buffer.pop();
                }
                if !self.buffer.is_empty() {
                    let value = serde_json::from_slice::<Value>(&self.buffer).map_err(|error| {
                        self.failed = true;
                        format!("invalid OMP lifecycle record: {error}")
                    })?;
                    let record = OmpRecord::from_value(value).inspect_err(|_| {
                        self.failed = true;
                    })?;
                    records.push(record);
                }
                self.buffer.clear();
                offset = line_end + 1;
            } else {
                offset = line_end;
            }
        }
        if self.buffer.len() > MAX_RECORD_BYTES {
            self.failed = true;
            return Err("OMP lifecycle record exceeds 64 KiB".into());
        }
        Ok(records)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OmpIdentity {
    session_id: String,
    session_file: Option<String>,
    cwd: PathBuf,
}

pub(crate) struct OmpState {
    expected_auth: String,
    last_seq: Option<u64>,
    identity: Option<OmpIdentity>,
    identity_key: Option<String>,
    target: Option<ResumeTarget>,
    agent_state: AgentState,
    connected: bool,
    identity_needs_confirmation: bool,
}

impl OmpState {
    pub(crate) fn new(expected_auth: String) -> Self {
        Self {
            expected_auth,
            last_seq: None,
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
        self.identity_needs_confirmation = false;
    }
    // Retain a confirmed target for the final hint, but make transport EOF
    // ineligible for another idle shutdown.
    fn transport_eof(&mut self) {
        let confirmed = self.agent_state == AgentState::Idle && !self.identity_needs_confirmation;
        self.agent_state = AgentState::Unknown;
        self.connected = false;
        if !confirmed {
            self.target = None;
        }
    }

    pub(crate) fn observe(&mut self, record: OmpRecord) -> bool {
        let Some(seq) = record.seq else {
            self.revoke();
            return false;
        };
        if record.version != Some(OMP_PROTOCOL_VERSION)
            || record.record_type.as_deref() != Some("snapshot")
            || self.expected_auth.is_empty()
            || record.auth.as_deref() != Some(self.expected_auth.as_str())
            || record.session_id.as_deref().is_none_or(str::is_empty)
            || record.cwd.as_deref().is_none_or(str::is_empty)
            || record.session_file.as_deref().is_some_and(str::is_empty)
            || self.last_seq.is_some_and(|previous| seq <= previous)
        {
            self.revoke();
            return false;
        }
        let session_id = record.session_id.expect("validated session id");
        let cwd = PathBuf::from(record.cwd.expect("validated cwd"));
        let session_file = record.session_file;
        let identity = OmpIdentity {
            session_id: session_id.clone(),
            session_file: session_file.clone(),
            cwd: cwd.clone(),
        };
        self.last_seq = Some(seq);
        self.connected = true;
        if self.identity.as_ref() != Some(&identity) {
            let had_identity = self.identity.is_some();
            self.identity = Some(identity);
            self.identity_key = Some(format!(
                "{}\u{0}{}\u{0}{}",
                session_id,
                session_file.as_deref().unwrap_or(""),
                cwd.display()
            ));
            self.clear_state();
            self.identity_needs_confirmation = had_identity || self.last_seq != Some(1);
            if self.identity_needs_confirmation {
                return true;
            }
        } else if self.identity_needs_confirmation {
            self.identity_needs_confirmation = false;
        }

        if record.saved_history != Some(true) || session_file.is_none() {
            self.clear_state();
            return true;
        }
        if record.busy == Some(true)
            || record.queued_messages.is_some_and(|count| count > 0)
            || record.running_jobs.is_some_and(|count| count > 0)
            || record.running_subagents.is_some_and(|count| count > 0)
            || record.pending_deliveries.is_some_and(|count| count > 0)
        {
            self.agent_state = AgentState::Busy;
            self.target = None;
            return true;
        }
        if record.busy.is_none()
            || record.queued_messages.is_none()
            || record.running_jobs.is_none()
            || record.running_subagents.is_none()
            || record.pending_deliveries.is_none()
        {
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

    fn snapshot_seq(&self) -> Option<u64> {
        self.last_seq
    }

    fn resume_identity(&self) -> Option<&str> {
        self.target.as_ref().and(self.identity_key.as_deref())
    }

    fn current_identity(&self) -> Option<&OmpIdentity> {
        self.identity.as_ref()
    }

    pub(crate) fn shutdown_eligible(&self) -> bool {
        self.connected && self.agent_state == AgentState::Idle && self.target.is_some()
    }

    pub(crate) fn disconnect(&mut self) {
        self.revoke();
    }
}

const CONTROL_QUEUE_LIMIT: usize = 128 * 1024;
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
const DISCONNECT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
enum ShutdownPhase {
    Preparing,
    Ready,
    Committing,
}

#[derive(Clone, Debug)]
struct PendingShutdown {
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
struct OutboundRecord {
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
    revoked: bool,
    lost: bool,
    lost_at: Option<Instant>,
    next_request_id: u64,
}

impl OmpRuntime {
    fn new(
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
            revoked: false,
            lost: false,
            lost_at: None,
            next_request_id: 0,
            auth,
        };
        runtime.refresh_fds();
        runtime
    }

    #[cfg(test)]
    fn for_test(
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
        self.accepted = false;
        self.accepted_at = None;
        self.revoked = false;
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
                    self.revoked = true;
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

    pub(crate) fn pump(&mut self, _revents: &[i16]) -> Result<()> {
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

    pub(crate) fn request_shutdown(&mut self) -> Result<ShutdownAction> {
        if self.pending.is_some() || self.accepted {
            return Ok(ShutdownAction::WaitForChild);
        }
        if !self.replayable {
            return Ok(ShutdownAction::Noop);
        }
        if !self.state.shutdown_eligible() {
            return Ok(ShutdownAction::Noop);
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
            return Ok(ShutdownAction::Noop);
        }
        self.pending = Some(pending);
        Ok(ShutdownAction::Prepare)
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
        self.revoked = false;
    }
    pub(crate) fn cancel_shutdown(&mut self) -> Result<()> {
        self.cancel_shutdown_inner();
        Ok(())
    }

    pub(crate) fn shutdown_ready(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| pending.phase == ShutdownPhase::Ready)
    }

    pub(crate) fn commit_shutdown(&mut self) -> bool {
        let Some(pending) = self.pending.as_ref().cloned() else {
            return false;
        };
        if pending.phase != ShutdownPhase::Ready
            || !self.state.shutdown_eligible()
            || self.state.resume_identity() != Some(pending.identity.as_str())
        {
            self.cancel_shutdown_inner();
            return false;
        }
        if !self.queue("commit_shutdown", &pending) {
            self.fail_closed();
            return false;
        }
        if let Some(current) = self.pending.as_mut() {
            current.phase = ShutdownPhase::Committing;
        }
        true
    }

    pub(crate) fn shutdown_accepted(&self) -> bool {
        self.accepted
    }

    pub(crate) fn shutdown_revoked(&mut self) -> bool {
        let revoked = self.revoked;
        self.revoked = false;
        revoked
    }

    pub(crate) fn shutdown_tick(&mut self) -> Result<Option<&'static [u8]>> {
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
        Ok(None)
    }

    pub(crate) fn state(&self) -> AgentState {
        self.state.state()
    }

    pub(crate) fn resume_target(&self) -> Option<&ResumeTarget> {
        self.state.resume_target()
    }

    pub(crate) fn resume_identity(&self) -> Option<&str> {
        self.state.resume_identity()
    }

    pub(crate) fn resume_args(&self) -> Result<Vec<OsString>> {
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

    pub(crate) fn diagnostics(&self) -> String {
        format!(
            "OMP state={:?} connected={} pending={} accepted={}",
            self.state(),
            self.stream.is_some(),
            self.pending.is_some(),
            self.accepted
        )
    }

    pub(crate) fn disconnected(&self) -> bool {
        self.lost
    }

    pub(crate) fn disconnect_timed_out(&self) -> bool {
        self.lost_at
            .is_some_and(|at| at.elapsed() >= DISCONNECT_TIMEOUT)
    }

    pub(crate) fn shutdown_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(crate) fn fds(&self) -> &[PollFd] {
        &self.fds[..self.fd_count]
    }

    pub(crate) fn set_child_pid(&mut self, pid: u32) {
        self.child_pid = Some(pid);
    }

    #[cfg(test)]
    fn observe_test(&mut self, record: OmpRecord) {
        self.handle_record(record);
    }
}

const MANAGEMENT_COMMANDS: &[&str] = &[
    "acp",
    "auth",
    "auth-broker",
    "auth-gateway",
    "agents",
    "anonymize",
    "bench",
    "browser-relay",
    "cleanse",
    "collab",
    "commit",
    "completions",
    "__complete",
    "compress",
    "config",
    "dry-balance",
    "find",
    "gc",
    "grep",
    "gallery",
    "git",
    "grievances",
    "images",
    "img",
    "if-bench",
    "install",
    "join",
    "login",
    "models",
    "plugin",
    "plugins",
    "predict",
    "ps",
    "say",
    "clip",
    "play",
    "share",
    "session",
    "setup",
    "shell",
    "read",
    "render",
    "skill",
    "skills",
    "ssh",
    "stats",
    "stream",
    "update",
    "usage",
    "tiny-models",
    "token",
    "toks",
    "ttsr",
    "worktree",
    "wt",
    "search",
    "q",
    "web-search",
];

const STRING_OPTIONS: &[&str] = &[
    "--cwd",
    "--config",
    "--add-dir",
    "--mode",
    "--fork",
    "--provider",
    "--model",
    "--smol",
    "--slow",
    "--goal",
    "--plan",
    "--prewalk-into",
    "--plan-yolo-into",
    "--max-time",
    "--service-tier",
    "--api-key",
    "--system-prompt",
    "--system-prompt-template",
    "--append-system-prompt",
    "--provider-session-id",
    "--prompt-cache-key",
    "--session-dir",
    "--models",
    "--tools",
    "--thinking",
    "--export",
    "--hook",
    "--extension",
    "-e",
    "--trusted-extension",
    "--plugin-dir",
    "--skills",
    "--approval-mode",
    "--profile",
    "--alias",
];

const OPTIONAL_OPTIONS: &[&str] = &["--resume", "-r", "--restore", "--session"];

const VALUELESS_OPTIONS: &[&str] = &[
    "--help",
    "-h",
    "--version",
    "-v",
    "--allow-home",
    "--continue",
    "-c",
    "--from-claude",
    "--from-codex",
    "--no-session",
    "--no-tools",
    "--no-lsp",
    "--no-pty",
    "--hide-thinking",
    "--advisor",
    "--external-thinking",
    "--prewalk",
    "--no-prewalk",
    "--plan-yolo",
    "--print",
    "-p",
    "--print-thoughts",
    "--no-extensions",
    "--no-skills",
    "--no-rules",
    "--no-title",
    "--no-ui",
    "--auto-approve",
    "--yolo",
];

const ONE_SHOT_OPTIONS: &[&str] = &[
    "--resume",
    "-r",
    "--restore",
    "--session",
    "--continue",
    "-c",
    "--fork",
    "--from-claude",
    "--from-codex",
    "--goal",
];

fn long_option_name(value: &str) -> &str {
    if value.starts_with("--") {
        value.split_once('=').map_or(value, |(name, _)| name)
    } else {
        value
    }
}

fn inline_value(value: &str) -> Option<&str> {
    value
        .starts_with("--")
        .then(|| value.split_once('=').map(|(_, value)| value))
        .flatten()
}

fn is_option(value: &OsString) -> bool {
    value.to_str().is_some_and(|value| value.starts_with('-'))
}

fn in_table(table: &[&str], value: &str) -> bool {
    table.contains(&value)
}

fn consumes_value(name: &str, raw: &str, next: Option<&OsString>) -> bool {
    if raw.starts_with("--") && raw.contains('=') {
        return false;
    }
    if in_table(VALUELESS_OPTIONS, name) {
        return false;
    }
    let Some(next) = next else {
        return false;
    };
    if in_table(STRING_OPTIONS, name) {
        // Upstream's extension-aware parser keeps a flag-looking successor
        // separate for built-ins that can be shadowed by a boolean extension.
        return name != "--plan" || !is_option(next);
    }
    if in_table(OPTIONAL_OPTIONS, name) {
        return !is_option(next) && !next.is_empty();
    }
    name.starts_with("--") && !is_option(next)
}

// The supervisor cannot execute user extensions to obtain their flag metadata.
// Unless discovery is disabled, separate-token built-ins remain shadowable.
fn may_load_extensions(args: &[OsString]) -> bool {
    let mut index = 0;
    let mut explicit = false;
    let mut discovery_disabled = false;
    while index < args.len() {
        let Some(value) = args[index].to_str() else {
            index += 1;
            continue;
        };
        if value == "--" {
            break;
        }
        let name = long_option_name(value);
        if matches!(
            name,
            "--extension" | "-e" | "--hook" | "--trusted-extension"
        ) {
            explicit = true;
        }
        if name == "--no-extensions" && !value.contains('=') {
            discovery_disabled = true;
        }
        index += if consumes_value(name, value, args.get(index + 1)) {
            2
        } else {
            1
        };
    }
    explicit || !discovery_disabled
}

fn known_value_shadowed(
    name: &str,
    raw: &str,
    next: Option<&OsString>,
    consumed: bool,
    extensions_may_register: bool,
) -> bool {
    if !extensions_may_register || !raw.starts_with("--") || raw.contains('=') {
        return false;
    }
    if in_table(STRING_OPTIONS, name) || in_table(OPTIONAL_OPTIONS, name) {
        return consumed;
    }
    in_table(VALUELESS_OPTIONS, name) && next.is_some_and(|value| !is_option(value))
}

fn separate_unknown_value(name: &str, raw: &str, next: Option<&OsString>) -> bool {
    name.starts_with("--")
        && !raw.contains('=')
        && !in_table(STRING_OPTIONS, name)
        && !in_table(VALUELESS_OPTIONS, name)
        && !in_table(OPTIONAL_OPTIONS, name)
        && next.is_some_and(|value| !is_option(value))
}

fn direct_option(name: &str) -> bool {
    matches!(
        name,
        "--print" | "-p" | "--mode" | "--export" | "--alias" | "--help" | "-h" | "--version" | "-v"
    )
}

fn management_command(value: &str) -> bool {
    in_table(MANAGEMENT_COMMANDS, value)
}

fn passthrough(args: &[OsString], stdin_is_tty: bool) -> bool {
    if !stdin_is_tty {
        return true;
    }
    if args.first().and_then(|arg| arg.to_str()) == Some("help") {
        return true;
    }
    let mut index = 0;
    let mut saw_positional = false;
    while index < args.len() {
        let Some(value) = args[index].to_str() else {
            saw_positional = true;
            index += 1;
            continue;
        };
        if value == "--" {
            break;
        }
        let name = long_option_name(value);
        if direct_option(name) {
            return true;
        }
        if value.starts_with('-') {
            if consumes_value(name, value, args.get(index + 1)) {
                index += 2;
            } else {
                index += 1;
            }
            continue;
        }
        if !saw_positional && management_command(value) && value != "launch" {
            return true;
        }
        saw_positional = true;
        index += 1;
    }
    false
}

fn extension_value_valid(raw: &str, next: Option<&OsString>) -> bool {
    inline_value(raw).is_some_and(|value| !value.is_empty() && !value.starts_with('-'))
        || (inline_value(raw).is_none() && next.is_some_and(|value| !is_option(value)))
}

#[derive(Debug)]
struct Launch {
    initial: Vec<OsString>,
    persistent: Vec<OsString>,
    passthrough: bool,
    replayable: bool,
    trusted_extension: bool,
}

impl Launch {
    fn parse(args: &[OsString], stdin_is_tty: bool) -> Result<Self> {
        let passthrough = passthrough(args, stdin_is_tty);
        if passthrough {
            return Ok(Self {
                initial: args.to_vec(),
                persistent: Vec::new(),
                passthrough: true,
                replayable: true,
                trusted_extension: false,
            });
        }
        let mut persistent = Vec::new();
        let mut index = 0;
        let mut replayable = true;
        let mut trusted_extension = false;
        let mut ordinary_extension = false;
        let extensions_may_register = may_load_extensions(args);
        while index < args.len() {
            let arg = &args[index];
            let Some(value) = arg.to_str() else {
                index += 1;
                continue;
            };
            if value == "--" {
                break;
            }
            let name = long_option_name(value);
            let consumed = consumes_value(name, value, args.get(index + 1));
            if name == "--trusted-extension" {
                trusted_extension = true;
                if !extension_value_valid(value, args.get(index + 1)) {
                    return Err("--trusted-extension requires a non-empty value".into());
                }
            } else if matches!(name, "--extension" | "-e" | "--hook") {
                ordinary_extension = true;
            }
            if name == "--cwd" || in_table(ONE_SHOT_OPTIONS, name) {
                index += if consumed { 2 } else { 1 };
                continue;
            }
            if direct_option(name) {
                index += if consumed { 2 } else { 1 };
                continue;
            }
            if value.starts_with('-') {
                let known = in_table(STRING_OPTIONS, name) || in_table(VALUELESS_OPTIONS, name);
                let shadowed = known_value_shadowed(
                    name,
                    value,
                    args.get(index + 1),
                    consumed,
                    extensions_may_register,
                );
                let ambiguous = separate_unknown_value(name, value, args.get(index + 1));
                if shadowed || ambiguous {
                    replayable = false;
                    index += 2;
                } else if known {
                    persistent.push(arg.clone());
                    if consumed {
                        persistent.push(args[index + 1].clone());
                        index += 2;
                    } else {
                        index += 1;
                    }
                } else {
                    if !value.starts_with("--") {
                        replayable = false;
                    }
                    persistent.push(arg.clone());
                    if consumed {
                        persistent.push(args[index + 1].clone());
                        index += 2;
                    } else {
                        index += 1;
                    }
                }
            } else {
                index += 1;
            }
        }
        if trusted_extension && ordinary_extension {
            return Err(
                "--trusted-extension cannot be combined with --extension, -e, or --hook".into(),
            );
        }
        Ok(Self {
            initial: args.to_vec(),
            persistent,
            passthrough,
            replayable,
            trusted_extension,
        })
    }

    fn extension_flag(&self) -> &'static str {
        if self.trusted_extension {
            "--trusted-extension"
        } else {
            "--extension"
        }
    }
    pub(crate) fn inject_extension(&self, args: &[OsString], path: &OsStr) -> Vec<OsString> {
        let mut injected = args.to_vec();
        let values = [self.extension_flag().into(), path.to_os_string()];
        if let Some(index) = injected.iter().position(|arg| arg == "--") {
            injected.splice(index..index, values);
        } else {
            injected.extend(values);
        }
        injected
    }
}

pub struct Driver {
    launch: Launch,
    raw: Vec<OsString>,
}

impl Driver {
    pub fn new(args: &[OsString], stdin_is_tty: bool) -> Result<Self> {
        Ok(Self {
            launch: Launch::parse(args, stdin_is_tty)?,
            raw: args.to_vec(),
        })
    }

    pub fn initial_args(&mut self) -> Vec<OsString> {
        std::mem::take(&mut self.launch.initial)
    }

    pub fn passthrough_args(&self) -> Option<&[OsString]> {
        self.launch.passthrough.then_some(self.raw.as_slice())
    }

    pub fn passthrough_exec(&self) -> bool {
        self.launch.passthrough
    }
}

fn launch_auth() -> Result<String> {
    let mut file = std::fs::File::open("/dev/urandom")?;
    let mut bytes = [0u8; 32];
    file.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(crate) fn final_exit_hint(args: &[OsString]) -> String {
    format!(
        "Resume this session with\n{}",
        crate::supervisor::manual_command("omp", args)
    )
}

impl AgentDriver for Driver {
    fn program(&self) -> &'static str {
        "omp"
    }

    fn label(&self) -> &'static str {
        "OMP"
    }

    fn initial_args(&mut self) -> Vec<OsString> {
        self.initial_args()
    }

    fn launch(&mut self, args: &[OsString]) -> Result<ManagedLaunch> {
        let socket_directory = tempfile::Builder::new().prefix("pisolino-omp-").tempdir()?;
        let socket_path = socket_directory.path().join("control.sock");
        let listener = UnixListener::bind(&socket_path)?;
        listener.set_nonblocking(true)?;
        let extension_directory = tempfile::Builder::new()
            .prefix("pisolino-omp-extension-")
            .tempdir()?;
        let extension_path = extension_directory.path().join("omp_extension.ts");
        std::fs::write(&extension_path, include_str!("omp_extension.ts"))?;
        std::fs::write(
            extension_directory.path().join("omp_socket_writer.ts"),
            include_str!("omp_socket_writer.ts"),
        )?;
        std::fs::write(
            extension_directory.path().join("omp_shutdown_gate.ts"),
            include_str!("omp_shutdown_gate.ts"),
        )?;
        let auth = launch_auth()?;
        let connected = self
            .launch
            .inject_extension(args, extension_path.as_os_str());
        let env = vec![
            (
                "PISOLINO_OMP_SOCKET".into(),
                socket_path.clone().into_os_string(),
            ),
            ("PISOLINO_OMP_AUTH".into(), auth.clone().into()),
        ];
        let runtime = OmpRuntime::new(
            socket_directory,
            listener,
            extension_directory,
            auth,
            self.launch.persistent.clone(),
            self.launch.replayable,
        );
        Ok(ManagedLaunch {
            args: connected,
            env,
            runtime: AgentRuntime::Omp(runtime),
        })
    }

    fn prepare(&mut self, _args: &[OsString]) -> Result<()> {
        Ok(())
    }

    fn passthrough_args(&self) -> Option<&[OsString]> {
        self.passthrough_args()
    }

    fn passthrough_exec(&self) -> bool {
        self.passthrough_exec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::{
        ffi::OsString,
        io::{Read, Write},
        os::unix::ffi::OsStringExt,
    };

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(|value| OsString::from(*value)).collect()
    }

    #[test]
    fn initial_arguments_are_exact_bytes_and_resume_drops_one_shot_input() {
        let original = vec![
            OsString::from("--model=opus"),
            OsString::from("--resume"),
            OsString::from("old-session"),
            OsString::from_vec(vec![0xff]),
            OsString::from("initial prompt"),
            OsString::from("--extension=user-extension.ts"),
            OsString::from("--cwd"),
            OsString::from("/tmp/original"),
        ];
        let launch = Launch::parse(&original, true).unwrap();
        assert_eq!(launch.initial, original);
        assert_eq!(
            launch.persistent,
            args(&["--model=opus", "--extension=user-extension.ts",]),
        );

        let (mut runtime, _peer) = test_runtime();
        runtime.persistent = launch.persistent.clone();
        runtime.replayable = launch.replayable;
        let mut record = snapshot(
            1,
            "exact-session-id",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        );
        record.cwd = Some("/tmp/actual".into());
        runtime.observe_test(record);
        assert_eq!(
            runtime.resume_args().unwrap(),
            args(&[
                "--resume",
                "exact-session-id",
                "--model=opus",
                "--extension=user-extension.ts",
                "--cwd",
                "/tmp/actual",
            ])
        );
    }

    #[test]
    fn actual_omp_direct_launches_are_classified_without_promoting_option_values() {
        for values in [
            vec!["-p", "prompt"],
            vec!["--print=true", "prompt"],
            vec!["--mode", "text"],
            vec!["--mode", "json"],
            vec!["--mode", "rpc"],
            vec!["--mode", "acp"],
            vec!["--mode", "rpc-ui"],
            vec!["--mode=rpc"],
            vec!["--help"],
            vec!["-v"],
            vec!["auth"],
            vec!["acp"],
        ] {
            assert!(Launch::parse(&args(&values), true).unwrap().passthrough);
        }
        for values in [
            vec!["--model", "auth"],
            vec!["--extension", "auth", "prompt"],
            vec!["--unknown-extension", "auth", "prompt"],
        ] {
            assert!(!Launch::parse(&args(&values), true).unwrap().passthrough);
        }
        assert!(
            !Launch::parse(&args(&["launch", "prompt"]), true)
                .unwrap()
                .passthrough
        );
        assert!(
            !Launch::parse(&args(&["--", "--help"]), true)
                .unwrap()
                .passthrough
        );
        assert!(
            Launch::parse(&args(&["anything"]), false)
                .unwrap()
                .passthrough
        );
    }

    #[test]
    fn every_registered_management_command_bypasses_supervision() {
        for command in MANAGEMENT_COMMANDS {
            assert!(
                Launch::parse(&args(&[command]), true).unwrap().passthrough,
                "{command}"
            );
        }
    }
    #[test]
    fn selectors_and_bare_picker_are_not_replayed() {
        for values in [
            vec!["--resume", "session"],
            vec!["-r", "session"],
            vec!["--resume"],
            vec!["--continue", "prompt"],
            vec!["--restore", "session"],
            vec!["--session=session", "prompt"],
        ] {
            let launch = Launch::parse(&args(&values), true).unwrap();
            assert!(!launch.passthrough);
            let (mut runtime, _peer) = test_runtime();
            runtime.persistent = launch.persistent.clone();
            runtime.replayable = launch.replayable;
            runtime.observe_test(snapshot(
                1,
                "new",
                Some("/tmp/session.jsonl"),
                Some(true),
                Some(false),
                Some(0),
                Some(0),
                Some(0),
                Some(0),
            ));
            assert_eq!(
                runtime.resume_args().unwrap(),
                args(&["--resume", "new", "--cwd", "/tmp"])
            );
        }
    }

    #[test]
    fn known_valueless_options_do_not_consume_prompts_attachments_or_commands() {
        let launch = Launch::parse(
            &args(&["--no-extensions", "--no-tools", "initial prompt"]),
            true,
        )
        .unwrap();
        assert_eq!(launch.persistent, args(&["--no-extensions", "--no-tools"]));
        let (mut runtime, _peer) = test_runtime();
        runtime.persistent = launch.persistent.clone();
        runtime.replayable = launch.replayable;
        runtime.observe_test(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert_eq!(
            runtime.resume_args().unwrap(),
            args(&[
                "--resume",
                "session",
                "--no-extensions",
                "--no-tools",
                "--cwd",
                "/tmp"
            ])
        );

        let attachment = Launch::parse(
            &args(&["--no-extensions", "--no-tools", "@small.txt", "question"]),
            true,
        )
        .unwrap();
        assert_eq!(
            attachment.persistent,
            args(&["--no-extensions", "--no-tools"])
        );
        assert!(
            Launch::parse(&args(&["--no-title", "models"]), true)
                .unwrap()
                .passthrough
        );
    }

    #[test]
    fn ambiguous_long_options_disable_hibernation_before_prepare() {
        let unknown = Launch::parse(&args(&["--custom-boolean", "initial prompt"]), true).unwrap();
        assert!(!unknown.replayable);

        let extension_shadow = Launch::parse(
            &args(&["--extension", "/tmp/user.ts", "--plan", "initial prompt"]),
            true,
        )
        .unwrap();
        assert!(!extension_shadow.replayable);
        assert_eq!(extension_shadow.persistent, args(&[]));

        let (mut runtime, _peer) = test_runtime();
        runtime.persistent = unknown.persistent.clone();
        runtime.replayable = unknown.replayable;
        runtime.observe_test(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert!(runtime.resume_args().is_err());
        assert_eq!(runtime.request_shutdown().unwrap(), ShutdownAction::Noop);
    }

    #[test]
    fn extension_shadowed_arities_disable_hibernation_for_trusted_and_discovered_extensions() {
        for values in [
            vec![
                "--trusted-extension",
                "/tmp/user.ts",
                "--plan",
                "initial prompt",
            ],
            vec![
                "--trusted-extension",
                "/tmp/user.ts",
                "--model",
                "initial prompt",
            ],
            vec![
                "--trusted-extension",
                "/tmp/user.ts",
                "--no-tools",
                "initial prompt",
            ],
            vec!["--plan", "initial prompt"],
            vec!["--model", "initial prompt"],
            vec!["--no-tools", "initial prompt"],
        ] {
            let launch = Launch::parse(&args(&values), true).unwrap();
            assert_eq!(launch.initial, args(&values));
            assert!(!launch.replayable, "{values:?}");
            assert!(
                launch
                    .persistent
                    .iter()
                    .all(|arg| arg != &OsString::from("initial prompt")),
                "{values:?}"
            );
            let (mut runtime, _peer) = test_runtime();
            runtime.persistent = launch.persistent.clone();
            runtime.replayable = launch.replayable;
            runtime.observe_test(snapshot(
                1,
                "session",
                Some("/tmp/session.jsonl"),
                Some(true),
                Some(false),
                Some(0),
                Some(0),
                Some(0),
                Some(0),
            ));
            assert!(runtime.resume_args().is_err(), "{values:?}");
        }
    }

    #[test]
    fn extension_loader_values_are_not_replayed_or_prepared_when_shadowable() {
        for loader in ["--hook", "--extension", "--trusted-extension"] {
            let initial = args(&[loader, "/tmp/user.ts", "initial prompt"]);
            let launch = Launch::parse(&initial, true).unwrap();
            assert_eq!(launch.initial, initial);
            assert!(!launch.replayable, "{loader}");
            assert!(launch.persistent.is_empty(), "{loader}");

            let (mut runtime, _peer) = test_runtime();
            runtime.persistent = launch.persistent.clone();
            runtime.replayable = launch.replayable;
            runtime.observe_test(snapshot(
                1,
                "session",
                Some("/tmp/session.jsonl"),
                Some(true),
                Some(false),
                Some(0),
                Some(0),
                Some(0),
                Some(0),
            ));
            assert!(runtime.resume_args().is_err());
            assert_eq!(runtime.request_shutdown().unwrap(), ShutdownAction::Noop);
            assert!(!runtime.shutdown_pending());
        }
        for loader in [
            "--hook=/tmp/user.ts",
            "--extension=/tmp/user.ts",
            "--trusted-extension=/tmp/user.ts",
        ] {
            let launch = Launch::parse(&args(&[loader, "initial prompt"]), true).unwrap();
            assert!(launch.replayable, "{loader}");
            assert_eq!(launch.persistent, args(&[loader]));
        }
    }

    #[test]
    fn trusted_extension_mode_rejects_upstream_forbidden_mixing() {
        assert_eq!(
            Launch::parse(&args(&["--trusted-extension", "/tmp/user.ts"]), true)
                .unwrap()
                .extension_flag(),
            "--trusted-extension"
        );
        assert_eq!(
            Launch::parse(&args(&["--extension", "/tmp/user.ts"]), true)
                .unwrap()
                .extension_flag(),
            "--extension"
        );
        assert!(Launch::parse(
            &args(&[
                "--trusted-extension",
                "/tmp/trusted.ts",
                "--extension",
                "/tmp/ordinary.ts",
            ]),
            true,
        )
        .is_err());
    }

    #[test]
    fn injected_extension_preserves_user_extensions_and_option_boundary() {
        let ordinary = Launch::parse(
            &args(&["--extension", "/tmp/user.ts", "--", "prompt"]),
            true,
        )
        .unwrap();
        assert_eq!(
            ordinary.inject_extension(&ordinary.initial, OsStr::new("/tmp/owned.ts"),),
            args(&[
                "--extension",
                "/tmp/user.ts",
                "--extension",
                "/tmp/owned.ts",
                "--",
                "prompt",
            ])
        );

        let trusted = Launch::parse(
            &args(&["--trusted-extension", "/tmp/user.ts", "prompt"]),
            true,
        )
        .unwrap();
        assert_eq!(
            trusted.inject_extension(&trusted.initial, OsStr::new("/tmp/owned.ts")),
            args(&[
                "--trusted-extension",
                "/tmp/user.ts",
                "prompt",
                "--trusted-extension",
                "/tmp/owned.ts",
            ])
        );
    }

    #[test]
    fn separator_keeps_flag_shaped_prompt_out_of_classification_and_resume() {
        let launch =
            Launch::parse(&args(&["--model=opus", "--", "--print", "prompt"]), true).unwrap();
        assert!(!launch.passthrough);
        assert_eq!(launch.persistent, args(&["--model=opus"]));
    }

    #[test]
    fn omp_state_requires_saved_history_before_idle() {
        let mut state = OmpState::new("secret".into());
        state.observe(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(false),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert_eq!(state.state(), AgentState::Unknown);
        assert!(!state.shutdown_eligible());

        state.observe(snapshot(
            2,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert_eq!(state.state(), AgentState::Idle);
        assert_eq!(
            state
                .resume_target()
                .map(|target| target.session_id.as_str()),
            Some("session")
        );
    }

    #[test]
    fn omp_state_treats_each_busy_observation_as_busy() {
        for (busy, running_jobs, running_subagents) in [
            (Some(true), Some(0), Some(0)),
            (Some(false), Some(1), Some(0)),
            (Some(false), Some(0), Some(1)),
        ] {
            let mut state = OmpState::new("secret".into());
            state.observe(snapshot(
                1,
                "session",
                Some("/tmp/session.jsonl"),
                Some(true),
                busy,
                Some(0),
                running_jobs,
                running_subagents,
                Some(0),
            ));
            assert_eq!(state.state(), AgentState::Busy);
            assert!(!state.shutdown_eligible());
        }
    }

    #[test]
    fn pending_delivery_keeps_completed_jobs_busy() {
        let mut state = OmpState::new("secret".into());
        state.observe(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(1),
        ));
        assert_eq!(state.state(), AgentState::Busy);
    }

    #[test]
    fn switching_identity_revokes_the_old_resume_target_until_reconfirmed() {
        let mut state = OmpState::new("secret".into());
        state.observe(snapshot(
            1,
            "old",
            Some("/tmp/old.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert_eq!(state.state(), AgentState::Idle);

        state.observe(snapshot(
            2,
            "new",
            Some("/tmp/new.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert_eq!(state.state(), AgentState::Unknown);
        assert!(state.resume_target().is_none());

        state.observe(snapshot(
            3,
            "new",
            Some("/tmp/new.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert_eq!(state.state(), AgentState::Idle);
        assert_eq!(
            state
                .resume_target()
                .map(|target| target.session_id.as_str()),
            Some("new")
        );
    }

    #[test]
    fn invalid_records_revoke_idle_eligibility() {
        let mut state = OmpState::new("secret".into());
        state.observe(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert_eq!(state.state(), AgentState::Idle);

        let mut unsupported = snapshot(
            2,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        );
        unsupported.version = Some(2);
        state.observe(unsupported);
        assert_eq!(state.state(), AgentState::Unknown);
        assert!(state.resume_target().is_none());

        let mut missing = snapshot(
            3,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        );
        missing.session_id = None;
        state.observe(missing);
        assert_eq!(state.state(), AgentState::Unknown);

        state.disconnect();
        assert_eq!(state.state(), AgentState::Unknown);
    }

    #[test]
    fn decoder_accepts_partial_and_multiple_lines_but_bounds_each_record() {
        let first = wire_snapshot(&snapshot(
            1,
            "one",
            Some("/tmp/one.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        let second = wire_snapshot(&snapshot(
            2,
            "two",
            Some("/tmp/two.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        let mut decoder = OmpDecoder::new();
        let split = first.len() / 2;
        assert!(decoder.push(&first[..split]).unwrap().is_empty());
        let mut remainder = first[split..].to_vec();
        remainder.push(b'\n');
        remainder.extend_from_slice(&second);
        remainder.push(b'\n');
        let records = decoder.push(&remainder).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].seq, Some(1));
        assert_eq!(records[1].seq, Some(2));

        let oversized = vec![b'x'; MAX_RECORD_BYTES + 1];
        assert!(decoder.push(&oversized).is_err());
    }

    #[test]
    fn runtime_fails_closed_on_malformed_control_eof_and_oversized_records() {
        for payload in [b"not-json\n".to_vec(), {
            let mut oversized = vec![b'x'; MAX_RECORD_BYTES + 1];
            oversized.push(b'\n');
            oversized
        }] {
            let (mut runtime, mut peer) = test_runtime();
            runtime.set_child_pid(std::process::id());
            runtime.pump(&[]).unwrap();
            peer.write_all(&payload).unwrap();
            runtime.pump(&[]).unwrap();
            assert!(runtime.disconnected());
            assert_eq!(runtime.state(), AgentState::Unknown);
            assert!(!runtime.shutdown_pending());
        }

        let (mut runtime, peer) = test_runtime();
        runtime.set_child_pid(std::process::id());
        runtime.pump(&[]).unwrap();
        peer.shutdown(std::net::Shutdown::Write).unwrap();
        runtime.pump(&[]).unwrap();
        assert!(runtime.disconnected());
        assert_eq!(runtime.state(), AgentState::Unknown);
        assert!(!runtime.disconnect_timed_out());
    }

    #[test]
    fn orderly_control_eof_retains_confirmed_target_without_idle_eligibility() {
        let (mut runtime, peer) = test_runtime();
        runtime.set_child_pid(std::process::id());
        runtime.pump(&[]).unwrap();
        runtime.observe_test(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert_eq!(runtime.state(), AgentState::Idle);

        peer.shutdown(std::net::Shutdown::Write).unwrap();
        runtime.pump(&[]).unwrap();

        assert_eq!(runtime.state(), AgentState::Unknown);
        assert_eq!(
            runtime
                .resume_target()
                .map(|target| target.session_id.as_str()),
            Some("session")
        );
        assert_eq!(
            runtime.resume_args().unwrap(),
            args(&["--resume", "session", "--cwd", "/tmp"])
        );
        assert_eq!(runtime.request_shutdown().unwrap(), ShutdownAction::Noop);
    }

    #[test]
    fn truncated_control_record_revokes_confirmed_target() {
        let (mut runtime, mut peer) = test_runtime();
        runtime.set_child_pid(std::process::id());
        runtime.pump(&[]).unwrap();
        runtime.observe_test(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert!(runtime.resume_target().is_some());

        peer.write_all(b"{\"type\":\"snapshot\"").unwrap();
        peer.shutdown(std::net::Shutdown::Write).unwrap();
        runtime.pump(&[]).unwrap();

        assert_eq!(runtime.state(), AgentState::Unknown);
        assert!(runtime.resume_target().is_none());
        assert!(runtime.resume_args().is_err());
    }

    #[test]
    fn malformed_control_record_revokes_confirmed_target() {
        let (mut runtime, mut peer) = test_runtime();
        runtime.set_child_pid(std::process::id());
        runtime.pump(&[]).unwrap();
        runtime.observe_test(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert!(runtime.resume_target().is_some());

        peer.write_all(b"not-json\n").unwrap();
        runtime.pump(&[]).unwrap();

        assert_eq!(runtime.state(), AgentState::Unknown);
        assert!(runtime.resume_target().is_none());
        assert!(runtime.resume_args().is_err());
    }

    #[test]
    fn missing_or_non_string_record_type_revokes_confirmed_target_before_eof() {
        for payload in ["{}\n", "{\"type\":null}\n", "{\"type\":1}\n"] {
            let (mut runtime, mut peer) = test_runtime();
            runtime.set_child_pid(std::process::id());
            runtime.pump(&[]).unwrap();
            runtime.observe_test(snapshot(
                1,
                "session",
                Some("/tmp/session.jsonl"),
                Some(true),
                Some(false),
                Some(0),
                Some(0),
                Some(0),
                Some(0),
            ));
            assert_eq!(runtime.state(), AgentState::Idle);

            peer.write_all(payload.as_bytes()).unwrap();
            peer.shutdown(std::net::Shutdown::Write).unwrap();
            runtime.pump(&[]).unwrap();

            assert_eq!(runtime.state(), AgentState::Unknown);
            assert!(runtime.resume_target().is_none());
            assert!(runtime.resume_args().is_err());
        }
    }

    fn wire_snapshot(record: &OmpRecord) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "version": record.version,
            "type": record.record_type.as_deref(),
            "request_id": record.request_id.as_deref(),
            "seq": record.seq,
            "auth": record.auth.as_deref(),
            "session_id": record.session_id.as_deref(),
            "session_file": record.session_file.as_deref(),
            "cwd": record.cwd.as_deref(),
            "saved_history": record.saved_history,
            "busy": record.busy,
            "queued_messages": record.queued_messages,
            "running_jobs": record.running_jobs,
            "running_subagents": record.running_subagents,
            "pending_deliveries": record.pending_deliveries,
        }))
        .unwrap()
    }

    #[allow(clippy::too_many_arguments)]
    fn snapshot(
        seq: u64,
        session_id: &str,
        session_file: Option<&str>,
        saved_history: Option<bool>,
        busy: Option<bool>,
        queued_messages: Option<u64>,
        running_jobs: Option<u64>,
        running_subagents: Option<u64>,
        pending_deliveries: Option<u64>,
    ) -> OmpRecord {
        OmpRecord {
            version: Some(1),
            record_type: Some("snapshot".into()),
            request_id: None,
            seq: Some(seq),
            auth: Some("secret".into()),
            session_id: Some(session_id.into()),
            session_file: session_file.map(str::to_owned),
            cwd: Some("/tmp".into()),
            saved_history,
            busy,
            queued_messages,
            running_jobs,
            running_subagents,
            pending_deliveries,
        }
    }

    #[test]
    fn prepared_shutdown_for_old_identity_cannot_commit_after_switch() {
        let (mut runtime, mut peer) = test_runtime();
        runtime.set_child_pid(std::process::id());
        runtime.pump(&[]).unwrap();
        runtime.observe_test(snapshot(
            1,
            "session-a",
            Some("/tmp/a.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert_eq!(runtime.request_shutdown().unwrap(), ShutdownAction::Prepare);
        runtime.pump(&[]).unwrap();
        let prepare = read_line(&mut peer);
        let request_id = serde_json::from_str::<Value>(&prepare).unwrap()["request_id"]
            .as_str()
            .unwrap()
            .to_owned();
        peer.write_all(
            serde_json::to_string(&serde_json::json!({
                "version": 1,
                "type": "ready",
                "request_id": request_id,
                "session_id": "session-a",
                "session_file": "/tmp/a.jsonl",
                "cwd": "/tmp",
                "seq": 1,
                "auth": "secret",
            }))
            .unwrap()
            .as_bytes(),
        )
        .unwrap();
        peer.write_all(b"\n").unwrap();
        runtime.pump(&[]).unwrap();
        assert!(runtime.shutdown_ready());
        runtime.observe_test(snapshot(
            2,
            "session-b",
            Some("/tmp/b.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert!(!runtime.shutdown_ready());
        assert!(!runtime.commit_shutdown());
    }

    #[test]
    fn partial_control_records_are_buffered_without_authorizing_stale_ack() {
        let (mut runtime, mut peer) = test_runtime();
        runtime.set_child_pid(std::process::id());
        runtime.pump(&[]).unwrap();
        runtime.observe_test(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert_eq!(runtime.request_shutdown().unwrap(), ShutdownAction::Prepare);
        runtime.pump(&[]).unwrap();
        let prepare = read_line(&mut peer);
        let request_id = serde_json::from_str::<Value>(&prepare).unwrap()["request_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let ready = serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "type": "ready",
            "request_id": request_id,
            "session_id": "session",
            "session_file": "/tmp/session.jsonl",
            "cwd": "/tmp",
            "seq": 1,
            "auth": "secret",
        }))
        .unwrap();
        for chunk in ready.chunks(3) {
            peer.write_all(chunk).unwrap();
            runtime.pump(&[]).unwrap();
        }
        assert!(!runtime.shutdown_ready());
        peer.write_all(b"\n").unwrap();
        runtime.pump(&[]).unwrap();
        assert!(runtime.shutdown_ready());
    }

    #[test]
    fn busy_transition_cancels_ready_shutdown_and_stale_acceptance() {
        let (mut runtime, mut peer) = test_runtime();
        runtime.set_child_pid(std::process::id());
        runtime.pump(&[]).unwrap();
        runtime.observe_test(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert_eq!(runtime.request_shutdown().unwrap(), ShutdownAction::Prepare);
        runtime.pump(&[]).unwrap();
        let prepare = read_line(&mut peer);
        let request_id = serde_json::from_str::<Value>(&prepare).unwrap()["request_id"]
            .as_str()
            .unwrap()
            .to_owned();
        peer.write_all(
            serde_json::to_string(&serde_json::json!({
                "version": 1,
                "type": "ready",
                "request_id": request_id,
                "session_id": "session",
                "session_file": "/tmp/session.jsonl",
                "cwd": "/tmp",
                "seq": 1,
                "auth": "secret",
            }))
            .unwrap()
            .as_bytes(),
        )
        .unwrap();
        peer.write_all(b"\n").unwrap();
        runtime.pump(&[]).unwrap();
        assert!(runtime.shutdown_ready());
        runtime.observe_test(snapshot(
            2,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(true),
            Some(0),
            Some(1),
            Some(0),
            Some(0),
        ));
        assert!(!runtime.shutdown_ready());
        assert!(!runtime.commit_shutdown());
        peer.write_all(
            serde_json::to_string(&serde_json::json!({
                "version": 1,
                "type": "accepted",
                "request_id": request_id,
                "session_id": "session",
                "session_file": "/tmp/session.jsonl",
                "cwd": "/tmp",
                "seq": 1,
                "auth": "secret",
            }))
            .unwrap()
            .as_bytes(),
        )
        .unwrap();
        peer.write_all(b"\n").unwrap();
        runtime.pump(&[]).unwrap();
        assert!(!runtime.shutdown_accepted());
    }

    #[test]
    fn accepted_shutdown_can_be_revoked_by_matching_rejection() {
        let (mut runtime, mut peer) = test_runtime();
        runtime.set_child_pid(std::process::id());
        runtime.pump(&[]).unwrap();
        runtime.observe_test(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
        ));
        assert_eq!(runtime.request_shutdown().unwrap(), ShutdownAction::Prepare);
        runtime.pump(&[]).unwrap();
        let prepare = read_line(&mut peer);
        let request_id = serde_json::from_str::<Value>(&prepare).unwrap()["request_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let ready = serde_json::json!({
            "version": 1,
            "type": "ready",
            "request_id": request_id,
            "session_id": "session",
            "session_file": "/tmp/session.jsonl",
            "cwd": "/tmp",
            "seq": 1,
            "auth": "secret",
        });
        peer.write_all(format!("{ready}\n").as_bytes()).unwrap();
        runtime.pump(&[]).unwrap();
        assert!(runtime.shutdown_ready());
        assert!(runtime.commit_shutdown());
        runtime.pump(&[]).unwrap();
        let commit = read_line(&mut peer);
        let commit_request = serde_json::from_str::<Value>(&commit).unwrap();
        let accepted = serde_json::json!({
            "version": 1,
            "type": "accepted",
            "request_id": request_id,
            "session_id": "session",
            "session_file": "/tmp/session.jsonl",
            "cwd": "/tmp",
            "seq": 1,
            "auth": "secret",
        });
        let rejected = serde_json::json!({
            "version": 1,
            "type": "rejected",
            "request_id": commit_request["request_id"],
            "session_id": "session",
            "session_file": "/tmp/session.jsonl",
            "cwd": "/tmp",
            "seq": 1,
            "auth": "secret",
        });
        peer.write_all(format!("{accepted}\n{rejected}\n").as_bytes())
            .unwrap();
        runtime.pump(&[]).unwrap();
        assert!(!runtime.shutdown_accepted());
        assert!(runtime.shutdown_revoked());
        assert!(!runtime.disconnected());
    }

    #[test]
    fn accepted_shutdown_times_out_without_child_exit() {
        let (mut runtime, _peer) = test_runtime();
        runtime.accepted = true;
        runtime.accepted_at = Some(Instant::now() - SHUTDOWN_TIMEOUT);
        assert!(runtime.shutdown_tick().is_err());
        assert!(!runtime.shutdown_accepted());
        assert!(runtime.disconnected());
    }

    fn test_runtime() -> (OmpRuntime, std::os::unix::net::UnixStream) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("control.sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        listener.set_nonblocking(true).unwrap();
        let (runtime, peer) = OmpRuntime::for_test(directory, listener, path, "secret".into());
        peer.set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        (runtime, peer)
    }

    fn read_line(stream: &mut std::os::unix::net::UnixStream) -> String {
        let mut bytes = Vec::new();
        loop {
            let mut byte = [0u8; 1];
            stream.read_exact(&mut byte).unwrap();
            bytes.push(byte[0]);
            if byte[0] == b'\n' {
                return String::from_utf8(bytes).unwrap();
            }
        }
    }
}
