mod daemon;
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
    /// Remove finished jobs with no outstanding deliveries.
    Purge,
    Service {
        action: Service,
    },
    Doctor,
}
#[derive(Clone, Copy, ValueEnum)]
enum Service {
    Install,
    Uninstall,
    Status,
}
#[derive(Clone, ValueEnum)]
enum Kind {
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
    #[arg(long, default_value_t = 1)]
    confirm: u32,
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
    /// Repeat for multiple destinations: webhook:URL, shell:COMMAND, tmux:%N, notify or AGENT:SESSION.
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
        let probe = match self.kind {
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
            wake.push(match kind {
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
                },
                "claude" | "codex" | "pi" | "opencode" => Wake::Agent {
                    program: kind.into(),
                    session: target.into(),
                    cwd: cwd.clone(),
                },
                _ => bail!("unknown wake target"),
            });
        }
        let j = Job {
            context: self.context,
            probe,
            condition,
            interval: duration(&self.every)?,
            jitter_pct: self.jitter_pct,
            timeout: duration(&self.timeout)?,
            sample_timeout: duration(&self.sample_timeout)?,
            confirm: self.confirm,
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
async fn execute(cmd: Command) -> Result<(Value, u8)> {
    let root = match std::env::var_os("FURIN_HOME") {
        Some(s) => PathBuf::from(s),
        None => PathBuf::from(std::env::var_os("HOME").context("missing HOME")?).join(".furin"),
    };
    ensure!(root.is_absolute(), "expected absolute state directory");
    match cmd {
        Command::Daemon => {
            daemon::serve(&root).await?;
            return Ok((json!({"stopped":true}), 0));
        }
        Command::Service { action } => return Ok((service::manage(&root, action).await?, 0)),
        _ => {}
    }
    daemon::ensure_daemon(&root).await?;
    let v = match cmd {
        Command::Probe(a) => daemon::call(&root, "probe", json!(a.job()?)).await?,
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
                    Some("running") => {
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
        Command::Doctor => {
            use std::os::unix::fs::PermissionsExt;
            json!({"daemon":daemon::call(&root,"ping",json!({})).await?,"socket_mode":format!("{:o}",std::fs::metadata(root.join("furin.sock"))?.permissions().mode()&0o777),"database_present":root.join("state.db").exists()})
        }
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
    match execute(cli.command).await {
        Ok((value, code)) => {
            if cli.json {
                println!("{value}");
            } else {
                println!("{}", serde_json::to_string_pretty(&value).unwrap());
            }
            code.into()
        }
        Err(e) => {
            if cli.json {
                println!("{}", json!({"error":e.to_string()}));
            } else {
                eprintln!("furin: {e}");
            }
            3.into()
        }
    }
}
