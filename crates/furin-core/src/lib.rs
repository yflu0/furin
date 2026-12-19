//! Shared observations from read-only probes.

use std::{path::PathBuf, time::SystemTime};

pub struct Observation {
    pub value: serde_json::Value,
    pub text: Option<String>,
    pub fingerprint: String,
    pub evidence: Vec<PathBuf>,
    pub at: SystemTime,
}

pub enum BlockReason {
    Locked,
    Minimized,
    Offscreen,
    PermissionDenied,
}

pub enum ProbeError {
    Transient(String),
    TargetLost(String),
    AuthExpired(String),
    Blocked(BlockReason),
}
