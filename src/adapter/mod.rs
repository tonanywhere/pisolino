pub mod codex;
use std::{ffi::OsString, path::PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    Unknown,
    Busy,
    Idle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResumeTarget {
    pub session_id: String,
    pub cwd: PathBuf,
}

pub trait AgentAdapter {
    fn state(&self) -> AgentState;
    fn resume_target(&self) -> Option<&ResumeTarget>;
    fn observe_client(&mut self, message: &serde_json::Value);
    fn observe_server(&mut self, message: &serde_json::Value);
    fn prepare_client(&mut self, _message: &mut serde_json::Value) -> bool {
        false
    }
    fn prepare_client_text(&mut self, text: &mut tungstenite::Utf8Bytes) -> bool;
    fn observe_server_text(&mut self, text: &str);
    fn resume_args(&self) -> crate::Result<Vec<OsString>>;
    fn exit_input(&self) -> &'static [u8];
    fn invalidate(&mut self);
    fn diagnostics(&self) -> String;
}

pub trait AgentDriver {
    fn program(&self) -> &'static str;
    fn label(&self) -> &'static str;
    fn initial_args(&mut self) -> Vec<OsString>;
    fn connected_args(&self, args: &[OsString], endpoint: &std::path::Path) -> Vec<OsString>;
    fn upstream(&self) -> &std::path::Path;
    fn prepare(&mut self, args: &[OsString]) -> crate::Result<()>;
    fn new_adapter(&self) -> Box<dyn AgentAdapter>;
    fn passthrough_args(&self) -> Option<&[OsString]> {
        None
    }
}

pub fn driver(name: &str, args: &[OsString]) -> crate::Result<Box<dyn AgentDriver>> {
    match name {
        "codex" => Ok(Box::new(codex::Driver::new(args)?)),
        _ => Err(format!("unsupported agent: {name}").into()),
    }
}
