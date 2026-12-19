//! Tier 1 sampling. Each probe is configured by the local operator.
pub mod browser;
mod command;
mod native;
use anyhow::{ensure, Context, Result};
use furin_core::{
    process::{bounded, run, MAX_BYTES},
    Observation, ProbeError, ProbeSpec,
};
pub use furin_core::{BrowserDriver, Probe, Sample};
pub use reqwest::Client as HttpClient;
use reqwest::{
    header::{HeaderName, HeaderValue},
    Client, Method, Url,
};
use serde_json::{json, Value};
use serde_json_path::JsonPath;
use std::{io::ErrorKind, path::Path, time::UNIX_EPOCH};

pub fn validate(s: &ProbeSpec) -> Result<()> {
    match s {
        ProbeSpec::Browser { tab, read } => browser::validate(tab, read)?,
        ProbeSpec::Ax { window } | ProbeSpec::Visual { window } => {
            ensure!(
                window.window_id.is_some()
                    || window.bundle_id.is_some()
                    || window.title_regex.is_some(),
                "select a window identity"
            );
            if let Some(pattern) = &window.title_regex {
                regex::Regex::new(pattern).map_err(|_| anyhow::anyhow!("invalid title pattern"))?;
            }
            if let Some([x, y, w, h]) = window.region {
                ensure!(
                    x.is_finite()
                        && y.is_finite()
                        && w > 0.
                        && w <= 1.
                        && h > 0.
                        && h <= 1.
                        && (window.anchor.is_some()
                            || (x >= 0. && y >= 0. && x + w <= 1. && y + h <= 1.)),
                    "invalid region"
                );
            }
        }
        ProbeSpec::Http {
            url,
            method,
            headers,
            body,
            path,
        } => {
            let u = Url::parse(url).map_err(|_| anyhow::anyhow!("invalid HTTP URL"))?;
            ensure!(matches!(u.scheme(), "http" | "https"), "expected HTTP URL");
            ensure!(
                method == "GET" || method == "POST",
                "expected GET or read-only POST"
            );
            ensure!(method != "GET" || body.is_none(), "GET body unsupported");
            for (k, v) in headers {
                HeaderName::from_bytes(k.as_bytes()).context("invalid header name")?;
                HeaderValue::from_str(v).context("invalid header value")?;
            }
            if let Some(p) = path {
                JsonPath::parse(p).map_err(|_| anyhow::anyhow!("invalid JSONPath"))?;
            }
        }
        ProbeSpec::Cmd { argv, cwd } => ensure!(
            argv.first().is_some_and(|s| !s.is_empty()) && cwd.is_absolute(),
            "command needs executable and absolute cwd"
        ),
        ProbeSpec::Fs { path, .. } => ensure!(path.is_absolute(), "file path must be absolute"),
        ProbeSpec::Proc { pid, name } => ensure!(
            matches!((pid, name), (Some(1..=2147483647), None))
                || (pid.is_none() && name.as_ref().is_some_and(|n| !n.is_empty())),
            "select one positive PID or process name"
        ),
    };
    Ok(())
}
pub struct TierOne {
    pub spec: ProbeSpec,
    pub http: Client,
}
pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}
impl Probe for TierOne {
    fn sample(&self) -> Sample<'_> {
        Box::pin(async {
            self.observe().await.map_err(|e| {
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == ErrorKind::NotFound)
                {
                    ProbeError::TargetLost("target unavailable".into())
                } else {
                    ProbeError::Transient("sample unavailable".into())
                }
            })
        })
    }
}
impl TierOne {
    async fn observe(&self) -> Result<Observation> {
        match &self.spec {
            ProbeSpec::Visual { .. } | ProbeSpec::Ax { .. } | ProbeSpec::Browser { .. } => {
                anyhow::bail!("expected Tier 1 probe")
            }
            ProbeSpec::Http {
                url,
                method,
                headers,
                body,
                path,
            } => {
                let mut req = self
                    .http
                    .request(Method::from_bytes(method.as_bytes())?, url);
                for (k, v) in headers {
                    req = req.header(k, v);
                }
                if let Some(body) = body {
                    req = req.body(body.clone());
                }
                let mut response = req.send().await?;
                let status = response.status().as_u16();
                let mut bytes = Vec::new();
                while let Some(chunk) = response.chunk().await? {
                    ensure!(
                        bytes.len() + chunk.len() <= MAX_BYTES as usize,
                        "response exceeds limit"
                    );
                    bytes.extend_from_slice(&chunk);
                }
                let mut text = String::from_utf8_lossy(&bytes).into_owned();
                for (name, v) in headers {
                    if !v.is_empty()
                        && [
                            "authorization",
                            "cookie",
                            "proxy-authorization",
                            "x-api-key",
                        ]
                        .contains(&name.to_ascii_lowercase().as_str())
                    {
                        text = text.replace(v, "[redacted]");
                    }
                }
                let parsed = serde_json::from_str::<Value>(&text).ok();
                let selected = match (path, parsed) {
                    (Some(p), Some(v)) => {
                        let jp = JsonPath::parse(p)?;
                        let nodes = jp.query(&v).all();
                        match nodes.as_slice() {
                            [v] => Some((*v).clone()),
                            _ => Some(Value::Array(nodes.into_iter().cloned().collect())),
                        }
                    }
                    (_, v) => v,
                };
                Ok(Observation::new(
                    json!({"status":status,"json":selected}),
                    Some(text),
                ))
            }
            ProbeSpec::Cmd { argv, cwd } => {
                let (status, out, err) = command::sample(argv, cwd).await?;
                let stdout = String::from_utf8_lossy(&out).into_owned();
                let stderr = String::from_utf8_lossy(&err);
                Ok(Observation::new(
                    json!({"exit":status.code().unwrap_or(-1),"stdout":stdout,"stderr":stderr,"json":serde_json::from_str::<Value>(&stdout).ok()}),
                    Some(stdout),
                ))
            }
            ProbeSpec::Fs { path, content } => {
                let mut v = json!({"target":path,"exists":false});
                let mut text = None;
                match tokio::fs::metadata(path).await {
                    Err(e) if e.kind() == ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                    Ok(m) => {
                        v["exists"] = true.into();
                        v["size"] = m.len().into();
                        v["mtime_ms"] =
                            json!(m.modified()?.duration_since(UNIX_EPOCH)?.as_millis() as u64);
                        if *content && m.is_file() {
                            let data = bounded(tokio::fs::File::open(path).await?).await?;
                            v["content_hash"] = json!(furin_core::fingerprint(&data));
                            text = Some(String::from_utf8_lossy(&data).into_owned());
                        }
                        if *content && m.is_dir() {
                            let mut dir = tokio::fs::read_dir(path).await?;
                            let mut entries = Vec::new();
                            let mut size = 0;
                            while let Some(e) = dir.next_entry().await? {
                                let name = e.file_name().to_string_lossy().into_owned();
                                size += name.len() + 1;
                                ensure!(size <= MAX_BYTES as usize, "directory exceeds limit");
                                entries.push(name);
                            }
                            entries.sort();
                            v["entries"] = json!(entries);
                        }
                    }
                }
                Ok(Observation::new(v, text))
            }
            ProbeSpec::Proc { pid, name } => {
                let target = pid
                    .map(|p| p.to_string())
                    .or_else(|| name.clone())
                    .context("missing process selector")?;
                let pattern = regex::escape(&target);
                let args = if pid.is_some() {
                    vec!["/bin/ps", "-p", &target, "-o", "stat="]
                } else {
                    vec!["/usr/bin/pgrep", "-x", "--", &pattern]
                };
                let args = args.into_iter().map(String::from).collect::<Vec<_>>();
                let (s, out, _) = run(&args, Path::new("/"), &[]).await?;
                ensure!(s.success() || s.code() == Some(1), "process lookup failed");
                let exists = s.success()
                    && (pid.is_none()
                        || !String::from_utf8_lossy(&out).trim_start().starts_with('Z'));
                Ok(Observation::new(
                    json!({"exists":exists,"target":target}),
                    None,
                ))
            }
        }
    }
}

pub enum Configured {
    TierOne(TierOne),
    Native {
        target: furin_core::WindowTarget,
        visual: bool,
        binding: std::sync::Mutex<native::Binding>,
    },
    Browser {
        tab: furin_core::TabTarget,
        read: furin_core::BrowserRead,
        driver: browser::Browser,
    },
}
impl Configured {
    pub fn new(spec: ProbeSpec, http: Client) -> Self {
        match spec {
            ProbeSpec::Browser { tab, read } => Self::Browser {
                tab,
                read,
                driver: browser::Browser {
                    bound: Default::default(),
                },
            },
            ProbeSpec::Visual { window } => Self::Native {
                target: window,
                visual: true,
                binding: Default::default(),
            },
            ProbeSpec::Ax { window } => Self::Native {
                target: window,
                visual: false,
                binding: Default::default(),
            },
            spec => Self::TierOne(TierOne { spec, http }),
        }
    }
}
impl Probe for Configured {
    fn sample(&self) -> Sample<'_> {
        match self {
            Self::TierOne(p) => p.sample(),
            Self::Native {
                target,
                visual,
                binding,
            } => Box::pin(native::sample(target, *visual, binding)),
            Self::Browser { tab, read, driver } => driver.read(tab, read),
        }
    }
}
