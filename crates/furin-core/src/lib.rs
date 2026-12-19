//! Data shared by the scheduler, probes and wake adapters.
pub mod condition;
pub mod power;
pub mod process;
pub mod routing;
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

#[derive(schemars::JsonSchema, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProbeSpec {
    Visual {
        window: WindowTarget,
    },
    Ax {
        window: WindowTarget,
    },
    Browser {
        tab: TabTarget,
        read: BrowserRead,
    },
    Http {
        url: String,
        method: String,
        #[serde(default)]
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
        #[serde(default)]
        content: bool,
    },
    Proc {
        pid: Option<u32>,
        name: Option<String>,
    },
}
#[derive(schemars::JsonSchema, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowTarget {
    pub window_id: Option<u32>,
    pub bundle_id: Option<String>,
    pub title_regex: Option<String>,
    pub anchor: Option<String>,
    pub region: Option<[f64; 4]>,
}
#[derive(schemars::JsonSchema, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TabTarget {
    pub cdp: Option<String>,
    pub target_id: Option<String>,
    pub url_match: Option<String>,
}
#[derive(schemars::JsonSchema, Clone, Serialize, Deserialize)]
#[serde(tag = "op", content = "argument", rename_all = "snake_case")]
pub enum BrowserRead {
    ListTabs,
    Selector(String),
    Eval(String),
    Fetch(String),
    CaptureResponse(String),
}
impl ProbeSpec {
    /// Operator-facing identity. Exclude HTTP credentials, queries and command arguments.
    pub fn display_target(&self) -> String {
        let target = match self {
            Self::Http { url, .. } => url
                .split_once("://")
                .map(|(_, rest)| {
                    rest.split(['/', '?', '#'])
                        .next()
                        .unwrap_or("")
                        .rsplit('@')
                        .next()
                        .unwrap_or("")
                })
                .unwrap_or("HTTP")
                .to_owned(),
            Self::Cmd { argv, .. } => argv.first().cloned().unwrap_or_default(),
            Self::Fs { path, .. } => path.display().to_string(),
            Self::Proc { pid, name } => name
                .clone()
                .unwrap_or_else(|| format!("PID {}", pid.unwrap_or_default())),
            Self::Browser { tab, .. } => tab.target_id.clone().unwrap_or_else(|| "Chrome".into()),
            Self::Visual { window } | Self::Ax { window } => window
                .bundle_id
                .clone()
                .unwrap_or_else(|| format!("#{}", window.window_id.unwrap_or_default())),
        };
        target.chars().take(160).collect()
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Visual { .. } => "visual",
            Self::Ax { .. } => "ax",
            Self::Browser { .. } => "browser",
            Self::Http { .. } => "http",
            Self::Cmd { .. } => "cmd",
            Self::Fs { .. } => "fs",
            Self::Proc { .. } => "proc",
        }
    }
}

#[derive(schemars::JsonSchema, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Wake {
    Auto,
    #[schemars(skip)]
    Live {
        primary: Box<Wake>,
        fallback_wake: Box<Wake>,
    },
    Wezterm {
        pane: String,
        socket: Option<String>,
    },
    Kitty {
        window: String,
        listen_on: Option<String>,
    },
    Iterm2 {
        session: String,
    },
    Orca {
        session: String,
        command: Option<PathBuf>,
        environment: Option<String>,
    },
    Paseo {
        session: String,
    },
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
        socket: Option<String>,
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
#[derive(
    schemars::JsonSchema,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    Debug,
    Default,
    Ord,
    PartialOrd,
)]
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
    WarmingUp,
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
impl BlockReason {
    pub fn code(&self) -> &'static str {
        match self {
            Self::WarmingUp => "ocr_warming_up",
            Self::Locked => "locked",
            Self::Minimized => "minimized",
            Self::Offscreen => "offscreen",
            Self::PermissionDenied => "permission_denied",
        }
    }
}
impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Blocked(reason) => reason.code(),
            Self::AuthExpired(_) => "auth_expired",
            Self::TargetLost(_) => "target_lost",
            Self::Transient(_) => "sample_unavailable",
        })
    }
}
impl std::error::Error for ProbeError {}
pub type Sample<'a> = Pin<Box<dyn Future<Output = Result<Observation, ProbeError>> + Send + 'a>>;
pub trait Probe: Send + Sync {
    fn sample(&self) -> Sample<'_>;
}
pub trait BrowserDriver: Send + Sync {
    fn read<'a>(&'a self, target: &'a TabTarget, operation: &'a BrowserRead) -> Sample<'a>;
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
