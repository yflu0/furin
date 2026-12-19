//! Data shared by the scheduler, probes and wake adapters.
pub mod condition;
pub mod power;
pub mod process;
pub mod scheduler;
pub mod store;
mod vault;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    future::Future,
    path::PathBuf,
    pin::Pin,
    time::{SystemTime, UNIX_EPOCH},
};

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
pub fn duration(s: &str) -> Result<i64> {
    Ok(humantime::parse_duration(s)?.as_millis().try_into()?)
}
pub fn id(prefix: &str) -> String {
    format!("{prefix}_{}", ulid::Ulid::new())
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProbeSpec {
    Http {
        url: String,
        method: String,
        headers: Vec<(String, String)>,
        body: Option<String>,
        path: Option<String>,
    },
    Cmd {
        argv: Vec<String>,
        cwd: PathBuf,
    },
    Fs {
        path: PathBuf,
        content: bool,
    },
    Proc {
        pid: Option<u32>,
        name: Option<String>,
    },
}
impl ProbeSpec {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Http { .. } => "http",
            Self::Cmd { .. } => "cmd",
            Self::Fs { .. } => "fs",
            Self::Proc { .. } => "proc",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Wake {
    Webhook {
        url: String,
        key: Option<String>,
    },
    Shell {
        argv: Vec<String>,
        cwd: PathBuf,
    },
    Agent {
        program: String,
        session: String,
        cwd: PathBuf,
    },
    Tmux {
        pane: String,
    },
    Notify,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Job {
    pub context: Option<String>,
    pub probe: ProbeSpec,
    pub condition: String,
    pub interval: i64,
    #[serde(default)]
    pub jitter_pct: u8,
    pub timeout: i64,
    pub sample_timeout: i64,
    pub confirm: u32,
    pub repeat: bool,
    pub cooldown: i64,
    pub wake: Vec<Wake>,
    pub power: Power,
}
impl Job {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.interval > 0
                && self.timeout > 0
                && self.sample_timeout > 0
                && self.confirm > 0
                && self.jitter_pct <= 100
                && self.cooldown >= 0,
            "invalid timing or confirmation count"
        );
        ensure!(
            self.timeout <= i64::MAX / 4
                && self.interval <= i64::MAX / 4
                && self.cooldown <= i64::MAX / 4
                && self.sample_timeout <= i64::MAX / 4,
            "duration too long"
        );
        condition::Condition::parse(&self.condition)?;
        Ok(())
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Default, Ord, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum Power {
    #[default]
    None,
    System,
    Display,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Observation {
    pub value: Value,
    pub text: Option<String>,
    pub fingerprint: String,
    pub at: i64,
    pub evidence: Vec<PathBuf>,
}
pub fn fingerprint(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
impl Observation {
    pub fn new(value: Value, text: Option<String>) -> Self {
        let fingerprint = fingerprint(&serde_json::to_vec(&(&value, &text)).expect("JSON value"));
        Self {
            value,
            text,
            fingerprint,
            at: now(),
            evidence: vec![],
        }
    }
    /// Durable history contains only typed probe metadata. Bodies, streams, paths and headers stay outside SQLite.
    pub fn summary(&self) -> Value {
        let mut fields = serde_json::Map::new();
        for key in ["status", "exit", "exists", "mtime_ms", "size"] {
            if let Some(v) = self
                .value
                .get(key)
                .filter(|v| v.is_boolean() || v.is_number())
            {
                fields.insert(key.into(), v.clone());
            }
        }
        json!({"value":fields,"fingerprint":self.fingerprint,"at":self.at})
    }
}
#[derive(Debug)]
pub enum BlockReason {
    Locked,
    Minimized,
    Offscreen,
    PermissionDenied,
}
#[derive(Debug)]
pub enum ProbeError {
    Transient(String),
    TargetLost(String),
    AuthExpired(String),
    Blocked(BlockReason),
}
pub type Sample<'a> = Pin<Box<dyn Future<Output = Result<Observation, ProbeError>> + Send + 'a>>;
pub trait Probe: Send + Sync {
    fn sample(&self) -> Sample<'_>;
}
pub trait BrowserDriver: Send + Sync {
    fn query_text<'a>(&'a self, selector: &'a str) -> Sample<'a>;
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Event {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    pub schema: String,
    pub event_id: String,
    pub job: String,
    pub probe: String,
    pub kind: String,
    pub result: Value,
    pub created_at: i64,
    pub untrusted: bool,
}
