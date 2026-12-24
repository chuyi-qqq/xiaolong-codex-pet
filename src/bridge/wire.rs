use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Event {
    UserPromptSubmit,
    PreToolUse,
    PermissionRequest,
    PostToolUse,
    PostModelRequest,
    Stop,
    Interrupt,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Completed,
    Failed,
    Cancelled,
}

// This is the entire IPC payload. No free-form string may cross this boundary.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Packet {
    pub event: Event,
    pub turn: u64,
    pub session: Option<u64>,
    pub request: Option<u64>,
    pub tokens: Option<u64>,
    pub outcome: Option<Outcome>,
}

pub fn fingerprint(value: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

pub fn pipe_name(test: Option<u32>) -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe
        .parent()?
        .to_str()?
        .trim_start_matches(r"\\?\")
        .to_lowercase();
    Some(format!(
        r"\\.\pipe\xiaolong-v1-{:016x}-{}",
        fingerprint(dir),
        test.unwrap_or(0)
    ))
}
