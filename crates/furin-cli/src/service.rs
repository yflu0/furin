use crate::{daemon, Service};
use anyhow::{ensure, Context, Result};
use plist::{Dictionary, Value as Plist};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::process::Command;
const LABEL: &str = "sh.furin.daemon";
async fn launch(args: &[&str]) -> Result<bool> {
    Ok(Command::new("/bin/launchctl")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await?
        .success())
}
pub async fn manage(root: &Path, action: Service) -> Result<Value> {
    let home = PathBuf::from(std::env::var_os("HOME").context("missing HOME")?);
    let path = home
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist"));
    let domain = format!("gui/{}", unsafe { libc::geteuid() });
    let label = format!("{domain}/{LABEL}");
    let loaded = launch(&["print", &label]).await?;
    match action {
        Service::Status => Ok(json!({"installed":path.exists(),"loaded":loaded})),
        Service::Uninstall => {
            if loaded {
                ensure!(
                    launch(&["bootout", &label]).await?,
                    "launchctl bootout failed"
                );
            }
            if path.exists() {
                fs::remove_file(path)?;
            }
            Ok(json!({"installed":false}))
        }
        Service::Install => {
            if loaded {
                return Ok(json!({"installed":path.exists(),"loaded":true}));
            }
            daemon::private_dir(root)?;
            let mut p = Dictionary::new();
            p.insert("Label".into(), LABEL.into());
            p.insert("RunAtLoad".into(), true.into());
            p.insert("KeepAlive".into(), true.into());
            p.insert(
                "ProgramArguments".into(),
                Plist::Array(vec![
                    std::env::current_exe()?
                        .to_str()
                        .context("invalid executable path")?
                        .into(),
                    "daemon".into(),
                ]),
            );
            let mut env = Dictionary::new();
            env.insert(
                "FURIN_HOME".into(),
                root.to_str().context("invalid state path")?.into(),
            );
            env.insert(
                "PATH".into(),
                std::env::var("PATH").unwrap_or_default().into(),
            );
            p.insert("EnvironmentVariables".into(), Plist::Dictionary(env));
            fs::create_dir_all(path.parent().unwrap())?;
            let temp = path.with_extension(format!("{}.tmp", std::process::id()));
            Plist::Dictionary(p).to_file_xml(&temp)?;
            fs::rename(temp, &path)?;
            if let Ok(info) = daemon::call(root, "ping", json!({})).await {
                if let Some(pid) = info["pid"].as_i64() {
                    ensure!(pid > 1, "invalid daemon PID");
                    unsafe { libc::kill(pid as i32, libc::SIGTERM) };
                }
            }
            ensure!(
                launch(&[
                    "bootstrap",
                    &domain,
                    path.to_str().context("invalid plist path")?
                ])
                .await?,
                "launchctl bootstrap failed"
            );
            for _ in 0..80 {
                if daemon::call(root, "ping", json!({})).await.is_ok() {
                    return Ok(json!({"installed":true,"loaded":true}));
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            anyhow::bail!("installed but daemon did not start")
        }
    }
}
