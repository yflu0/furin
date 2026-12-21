mod bridge;
mod cleanup;
use furin_cli::daemon;
mod install;
mod service;
use anyhow::{bail, ensure, Context, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};
use furin_core::{duration, Job, Power, ProbeSpec, Wake};
use serde_json::{json, Value};
use std::{path::PathBuf, time::Duration};

#[derive(Parser)]
#[command(
    name = "furin",
    version,
    about = "Watch local signals and wake on a condition"
)]
struct Cli {
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Run the per-user JSON-RPC service in the foreground.
    Daemon,
    /// Native Messaging stdio host launched by Chrome.
    BridgeNm {
        origin: Option<String>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        extra: Vec<String>,
    },
    Extension {
        #[command(subcommand)]
        action: Extension,
    },
    /// Start the MCP stdio server, or install its client configuration.
    Mcp {
        #[command(subcommand)]
        action: Option<install::McpAction>,
    },
    /// Install the embedded agent skill.
    Skill {
        #[command(subcommand)]
        action: install::SkillAction,
    },
    Windows,
    Locate {
        #[arg(long)]
        window: u32,
        #[arg(long)]
        text: String,
        #[arg(long,default_value="ocr",value_parser=["ocr","ax"])]
        source: String,
    },

    /// Sample a probe once.
    Probe(WatchArgs),
    /// Wait until matched (0), timed out (2), or failed (3).
    Wait(WatchArgs),
    /// Register a durable job and return its ID.
    Watch(WatchArgs),
    List,
    Get {
        id: String,
    },
    Cancel {
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        id: Option<String>,
        #[arg(long)]
        all: bool,
    },
    Logs {
        id: String,
    },
    /// Preview or execute per-user cleanup before removing Furin.app.
    Cleanup {
        /// List changes without writing anything (the default).
        #[arg(long, conflicts_with = "yes")]
        dry_run: bool,
        /// Apply the cleanup.
        #[arg(long)]
        yes: bool,
    },
    /// Remove finished jobs with no outstanding deliveries.
    Purge,
    Service {
        action: Service,
        /// Isolated LaunchAgent directory, labels and state for this installation.
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    Doctor,
    /// Inspect local services without starting them.
    Status,
    /// Install the CLI link in the current user’s local bin directory.
    Cli {
        #[command(subcommand)]
        action: CliAction,
    },
}
#[derive(Subcommand)]
enum CliAction {
    Install,
}
#[derive(Subcommand)]
enum Extension {
    Install {
        #[arg(long)]
        extension_id: Option<String>,
        /// Override the Chrome NativeMessagingHosts directory.
        #[arg(long)]
        dir: Option<PathBuf>,
    },
}
#[derive(Clone, Copy, ValueEnum)]
enum Service {
    /// Refresh a running sense helper after changing screen capture permission.
    RefreshPermissions,
    Install,
    /// Reload the agents using the executables in this installation.
    Reinstall,
    Uninstall,
    Status,
}
#[derive(Clone, ValueEnum)]
enum Kind {
    Ax,
    Visual,
    Browser,
    Http,
    Cmd,
    Fs,
    Proc,
}
#[derive(Clone, ValueEnum)]
enum Policy {
    None,
    System,
    Display,
}
#[derive(Args)]
struct WatchArgs {
    #[arg(value_enum)]
    kind: Kind,
    /// URL, filesystem path, process name or numeric PID.
    target: Option<String>,
    #[arg(long)]
    window: Option<u32>,
    #[arg(long)]
    bundle_id: Option<String>,
    #[arg(long)]
    title_regex: Option<String>,
    #[arg(long)]
    anchor: Option<String>,
    /// Normalized x,y,width,height. With an anchor, x and y are offsets.
    #[arg(long, allow_hyphen_values = true)]
    region: Option<String>,
    #[arg(long)]
    cdp: Option<String>,
    #[arg(long)]
    target_id: Option<String>,
    #[arg(long)]
    url_match: Option<String>,
    #[arg(long, group = "read")]
    list_tabs: bool,
    #[arg(long, group = "read")]
    selector: Option<String>,
    #[arg(long, group = "read")]
    eval: Option<String>,
    #[arg(long, group = "read")]
    fetch: Option<String>,
    #[arg(long, group = "read")]
    capture_response: Option<String>,

    #[arg(long, default_value = "")]
    until: String,
    #[arg(long, default_value = "1s")]
    every: String,
    #[arg(long, default_value_t = 0)]
    jitter_pct: u8,
    #[arg(long, default_value = "10m")]
    timeout: String,
    #[arg(long, default_value = "15s")]
    sample_timeout: String,
    #[arg(long)]
    confirm: Option<u32>,
    #[arg(long)]
    repeat: bool,
    #[arg(long, default_value = "0s")]
    cooldown: String,
    #[arg(long, value_enum, default_value = "system")]
    power: Policy,
    #[arg(long, conflicts_with = "repeat")]
    once: bool,
    /// Read file bytes or list directory entries.
    #[arg(long)]
    content: bool,
    #[arg(long,default_value="GET",value_parser=["GET","POST"])]
    method: String,
    /// Request header in Name:Value form. Use --header-env for credentials.
    #[arg(long)]
    header: Vec<String>,
    /// HeaderName=ENVIRONMENT_VARIABLE, resolved by the submitting CLI.
    #[arg(long)]
    header_env: Vec<String>,
    #[arg(long)]
    body: Option<String>,
    #[arg(long)]
    jsonpath: Option<String>,
    /// Operator note to include when resuming work.
    #[arg(long)]
    context: Option<String>,
    /// Long waits: auto delivers to the live host, then falls back to session resume and notification if delivery fails.
    /// Explicit routes: orca:ID, paseo:ID, tmux:%N, wezterm:PANE, kitty:WINDOW, iterm2:SESSION,
    /// AGENT:SESSION, notify, webhook:URL or shell:COMMAND. Repeat for multiple destinations.
    #[arg(long)]
    wake: Vec<String>,
    #[arg(long)]
    hmac_key_env: Option<String>,
    #[arg(long)]
    cwd: Option<PathBuf>,
    /// Command and literal arguments, following --.
    #[arg(last = true)]
    argv: Vec<String>,
}
impl WatchArgs {
    fn job(self) -> Result<Job> {
        let here = std::env::current_dir()?;
        let cwd = here.join(self.cwd.unwrap_or_default());
        let target = || self.target.clone().context("missing target");
        let confirm = self
            .confirm
            .unwrap_or(if matches!(self.kind, Kind::Visual) {
                2
            } else {
                1
            });
        let probe = match self.kind {
            Kind::Ax | Kind::Visual => {
                let region = self
                    .region
                    .map(|s| -> Result<[f64; 4]> {
                        s.split(',')
                            .map(str::parse)
                            .collect::<Result<Vec<_>, _>>()?
                            .try_into()
                            .map_err(|_| anyhow::anyhow!("expected x,y,width,height"))
                    })
                    .transpose()?;
                let window = furin_core::WindowTarget {
                    window_id: self.window,
                    bundle_id: self.bundle_id,
                    title_regex: self.title_regex,
                    anchor: self.anchor,
                    region,
                };
                if matches!(self.kind, Kind::Ax) {
                    ProbeSpec::Ax { window }
                } else {
                    ProbeSpec::Visual { window }
                }
            }
            Kind::Browser => {
                use furin_core::BrowserRead;
                let read = if self.list_tabs {
                    BrowserRead::ListTabs
                } else if let Some(s) = self.selector {
                    BrowserRead::Selector(s)
                } else if let Some(s) = self.fetch {
                    BrowserRead::Fetch(s)
                } else if let Some(s) = self.capture_response {
                    BrowserRead::CaptureResponse(s)
                } else {
                    furin_probes::browser::expression(
                        self.eval.as_deref().unwrap_or("document.title"),
                    )?
                };
                ProbeSpec::Browser {
                    tab: furin_core::TabTarget {
                        cdp: self.cdp,
                        target_id: self.target_id,
                        url_match: self.url_match,
                    },
                    read,
                }
            }
            Kind::Http => {
                let mut headers = Vec::new();
                for h in self.header {
                    let (k, v) = h.split_once(':').context("expected Header:Value")?;
                    headers.push((k.trim().into(), v.trim().into()));
                }
                for h in self.header_env {
                    let (k, var) = h.split_once('=').context("expected Header=ENV_NAME")?;
                    headers.push((
                        k.into(),
                        std::env::var(var).context("header environment variable unavailable")?,
                    ));
                }
                ProbeSpec::Http {
                    url: target()?,
                    method: self.method,
                    body: self.body,
                    path: self.jsonpath,
                    headers,
                }
            }
            Kind::Cmd => {
                let mut argv = self.target.into_iter().collect::<Vec<_>>();
                argv.extend(self.argv);
                ProbeSpec::Cmd {
                    argv,
                    cwd: cwd.clone(),
                }
            }
            Kind::Fs => ProbeSpec::Fs {
                path: here.join(target()?),
                content: self.content,
            },
            Kind::Proc => {
                let name = target()?;
                if name.bytes().all(|c| c.is_ascii_digit()) {
                    ProbeSpec::Proc {
                        pid: Some(name.parse()?),
                        name: None,
                    }
                } else {
                    ProbeSpec::Proc {
                        name: Some(name),
                        pid: None,
                    }
                }
            }
        };
        let condition = if self.until.is_empty() {
            match self.kind {
                Kind::Http => "status >= 200 && status < 300",
                Kind::Cmd => "exit == 0",
                _ => "exists()",
            }
            .into()
        } else {
            self.until
        };
        let mut wake = vec![];
        for w in self.wake {
            let (kind, target) = w.split_once(':').unwrap_or((&w, ""));
            wake.push(furin_core::routing::resolve(match kind {
                "auto" if w == "auto" => Wake::Auto,
                "orca" => Wake::Orca {
                    session: target.into(),
                    command: None,
                    environment: None,
                },
                "paseo" => Wake::Paseo {
                    session: target.into(),
                },
                "notify" if target.is_empty() => Wake::Notify,
                "webhook" => Wake::Webhook {
                    url: target.into(),
                    key: self
                        .hmac_key_env
                        .as_ref()
                        .map(std::env::var)
                        .transpose()
                        .context("missing signing key")?,
                },
                "shell" => Wake::Shell {
                    argv: vec!["/bin/sh".into(), "-c".into(), target.into()],
                    cwd: cwd.clone(),
                },
                "tmux" => Wake::Tmux {
                    pane: target.into(),
                    socket: None,
                },
                "wezterm" => Wake::Wezterm {
                    pane: target.into(),
                    socket: None,
                },
                "kitty" => Wake::Kitty {
                    window: target.into(),
                    listen_on: None,
                },
                "iterm2" => Wake::Iterm2 {
                    session: target.into(),
                },
                "claude" | "codex" | "pi" | "opencode" => Wake::Agent {
                    program: kind.into(),
                    session: target.into(),
                    cwd: cwd.clone(),
                },
                _ => bail!("unknown wake target"),
            })?);
        }
        let j = Job {
            context: self.context,
            probe,
            condition,
            interval: duration(&self.every)?,
            jitter_pct: self.jitter_pct,
            timeout: duration(&self.timeout)?,
            sample_timeout: duration(&self.sample_timeout)?,
            confirm,
            repeat: self.repeat,
            cooldown: duration(&self.cooldown)?,
            power: match self.power {
                Policy::Display => Power::Display,
                Policy::System => Power::System,
                Policy::None => Power::None,
            },
            wake,
        };
        j.validate()
            .map_err(|_| anyhow::anyhow!("invalid condition or timing settings"))?;
        furin_probes::validate(&j.probe)?;
        for w in &j.wake {
            furin_wake::validate(w)?;
        }
        Ok(j)
    }
}
#[derive(Clone)]
struct McpBackend(PathBuf);
impl furin_mcp::Backend for McpBackend {
    async fn call(&self, method: &'static str, params: Value) -> Result<Value> {
        if matches!(method, "windows" | "locate") {
            return furin_sense_client::sense(method, params)
                .await
                .context("window observation failed; check FurinSense with furin doctor");
        }
        daemon::ensure_daemon(&self.0)
            .await
            .context("cannot connect to furin daemon; run furin doctor")?;
        if method == "doctor" {
            doctor(&self.0).await
        } else {
            daemon::call(&self.0, method, params).await
        }
    }
}
fn host_registered() -> Result<bool> {
    let manifest = std::fs::read(bridge::manifest()?)
        .ok()
        .and_then(|v| serde_json::from_slice::<Value>(&v).ok());
    Ok(manifest.is_some_and(|v| {
        v["name"] == "sh.furin.bridge"
            && v["type"] == "stdio"
            && v["path"]
                .as_str()
                .is_some_and(|s| std::path::Path::new(s).is_file())
            && v["allowed_origins"]
                .as_array()
                .is_some_and(|v| !v.is_empty())
    }))
}
async fn doctor(root: &std::path::Path) -> Result<Value> {
    use std::os::unix::fs::PermissionsExt;
    let daemon = daemon::call(root, "ping", json!({})).await?;
    let status = tokio::time::timeout(
        Duration::from_secs(2),
        furin_sense_client::sense("status", json!({})),
    )
    .await
    .ok()
    .and_then(Result::ok);
    let host_valid = host_registered()?;
    let pid = format!("pid {}(", daemon["pid"]);
    let assertions = tokio::process::Command::new("/usr/bin/pmset")
        .args(["-g", "assertions"])
        .output()
        .await
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            let text = String::from_utf8_lossy(&o.stdout);
            ["PreventUserIdleSystemSleep", "PreventUserIdleDisplaySleep"]
                .into_iter()
                .filter(|name| {
                    text.lines().any(|l| {
                        l.contains(&pid) && l.contains("Furin active watches") && l.contains(name)
                    })
                })
                .collect::<Vec<_>>()
        });
    Ok(
        json!({"daemon":daemon,"socket_mode":format!("{:o}",std::fs::metadata(root.join("furin.sock"))?.permissions().mode()&0o777),"database_present":root.join("state.db").exists(),"sense":{"reachable":status.is_some(),"permissions":status},"power_assertions":assertions,"chrome_host_manifest":host_valid,"cdp_reachable":furin_probes::browser::reachable().await}),
    )
}
async fn execute(cmd: Command) -> Result<(Value, u8)> {
    let root = match std::env::var_os("FURIN_HOME") {
        Some(s) => PathBuf::from(s),
        None => PathBuf::from(std::env::var_os("HOME").context("missing HOME")?).join(".furin"),
    };
    ensure!(root.is_absolute(), "expected absolute state directory");
    match cmd {
        Command::Cleanup { yes, .. } => return cleanup::run(&root, !yes).await,
        Command::Cli {
            action: CliAction::Install,
        } => return Ok((install::cli_link()?, 0)),
        Command::Status => {
            let budget = Duration::from_secs(2);
            let (daemon, sense) = tokio::join!(
                tokio::time::timeout(budget, daemon::call(&root, "status", json!({}))),
                tokio::time::timeout(budget, furin_sense_client::sense("status", json!({})))
            );
            return Ok((
                json!({"state_dir":root,"daemon":daemon.ok().and_then(Result::ok),
                "sense":sense.ok().and_then(Result::ok),"chrome_host":host_registered()?}),
                0,
            ));
        }
        Command::Mcp { action: None } => {
            furin_mcp::serve(McpBackend(root)).await?;
            return Ok((Value::Null, 0));
        }
        Command::Mcp {
            action: Some(action),
        } => return Ok((install::mcp(action)?, 0)),
        Command::Skill { action } => return Ok((install::skill(action)?, 0)),
        Command::BridgeNm { .. } => {
            bridge::host(&root).await?;
            return Ok((Value::Null, 0));
        }
        Command::Extension {
            action: Extension::Install { extension_id, dir },
        } => {
            return Ok((
                bridge::install(&root, extension_id.as_deref(), dir.as_deref())?,
                0,
            ))
        }
        Command::Windows => return Ok((furin_sense_client::sense("windows", json!({})).await?, 0)),
        Command::Locate {
            window,
            text,
            source,
        } => {
            return Ok((
                furin_sense_client::sense(
                    "locate",
                    json!({"window_id":window,"text":text,"source":source}),
                )
                .await?,
                0,
            ))
        }
        Command::Daemon => {
            daemon::serve(&root).await?;
            return Ok((json!({"stopped":true}), 0));
        }
        Command::Service { action, dir } => {
            return Ok((service::manage(&root, action, dir.as_deref()).await?, 0))
        }
        _ => {}
    }
    daemon::ensure_daemon(&root).await?;
    let v = match cmd {
        Command::Probe(mut a) => {
            a.confirm.get_or_insert(1);
            daemon::call(&root, "probe", json!(a.job()?)).await?
        }
        Command::Watch(a) => daemon::call(&root, "watch", json!(a.job()?)).await?,
        Command::Wait(a) => {
            ensure!(!a.repeat, "wait supports once mode");
            let j = a.job()?;
            let job = daemon::call(&root, "watch", json!(j)).await?;
            loop {
                let v = match daemon::call(&root, "get", job.clone()).await {
                    Ok(value) => value,
                    Err(e) if e.downcast_ref::<std::io::Error>().is_some() => {
                        daemon::ensure_daemon(&root).await?;
                        daemon::call(&root, "get", job.clone()).await?
                    }
                    Err(e) => return Err(e),
                };
                let code = match v["state"].as_str() {
                    Some("running" | "suspended") => {
                        tokio::time::sleep(Duration::from_millis(75)).await;
                        continue;
                    }
                    Some("matched") => 0,
                    Some("timed_out") => 2,
                    _ => 3,
                };
                return Ok((v, code));
            }
        }
        Command::List => daemon::call(&root, "list", json!({})).await?,
        Command::Get { id } => daemon::call(&root, "get", json!({"id":id})).await?,
        Command::Logs { id } => daemon::call(&root, "logs", json!({"id":id})).await?,
        Command::Cancel { id, all } => {
            daemon::call(&root, "cancel", json!({"id":id,"all":all})).await?
        }
        Command::Purge => daemon::call(&root, "purge", json!({})).await?,
        Command::Doctor => doctor(&root).await?,
        _ => unreachable!(),
    };
    Ok((v, 0))
}
#[tokio::main(worker_threads = 2)]
async fn main() -> std::process::ExitCode {
    let cli = match Cli::try_parse() {
        Ok(v) => v,
        Err(e) if !e.use_stderr() => e.exit(),
        Err(_) => {
            if std::env::args_os().any(|a| a == "--json") {
                println!("{{\"error\":\"invalid command arguments\"}}")
            } else {
                eprintln!("Invalid arguments. Run furin --help for usage.");
            }
            return 3.into();
        }
    };
    let stdio = matches!(
        cli.command,
        Command::BridgeNm { .. } | Command::Mcp { action: None }
    );
    match execute(cli.command).await {
        Ok((_, code)) if stdio => code.into(),
        Ok((value, code)) => {
            if cli.json {
                println!("{value}");
            } else {
                println!("{}", serde_json::to_string_pretty(&value).unwrap());
            }
            code.into()
        }
        Err(e) => {
            if cli.json && !stdio {
                println!("{}", json!({"error":e.to_string()}));
            } else {
                eprintln!("furin: {e}");
            }
            3.into()
        }
    }
}
