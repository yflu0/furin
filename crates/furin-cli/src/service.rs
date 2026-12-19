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
pub async fn manage(root: &Path, action: Service, dir: Option<&Path>) -> Result<Value> {
    let home = PathBuf::from(std::env::var_os("HOME").context("missing HOME")?);
    let directory = match dir {
        Some(d) => std::env::current_dir()?.join(d),
        None => home.join("Library/LaunchAgents"),
    };
    let suffix = dir
        .map(|_| {
            format!(
                ".{}",
                &furin_core::fingerprint(directory.as_os_str().as_encoded_bytes())[..16]
            )
        })
        .unwrap_or_default();
    let state = if dir.is_some() {
        directory.join("state")
    } else {
        root.to_owned()
    };
    let sense = manage_one(&state, &home, &directory, action, "sense", &suffix).await?;
    let mut daemon = manage_one(&state, &home, &directory, action, "daemon", &suffix).await?;
    daemon["sense"] = sense;
    daemon["state_dir"] = json!(state);
    Ok(daemon)
}
fn helper(home: &Path) -> Result<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path) = std::env::var_os("FURIN_SENSE_BIN") {
        candidates.push(PathBuf::from(path));
    }
    let exe = std::env::current_exe()?;
    if let Some(bundle) = furin_cli::bundle::locate(&exe)? {
        candidates.push(bundle.helper);
    }
    candidates.push(exe.with_file_name("FurinSense"));
    for base in [home.join("Applications"), PathBuf::from("/Applications")] {
        candidates.push(base.join("Furin.app/Contents/MacOS/FurinSense"));
    }
    candidates
        .into_iter()
        .find(|p| p.is_absolute() && p.is_file())
        .context("install FurinSense alongside furin or set FURIN_SENSE_BIN to its absolute path")
}
async fn manage_one(
    root: &Path,
    home: &Path,
    directory: &Path,
    action: Service,
    role: &str,
    suffix: &str,
) -> Result<Value> {
    let name = format!("sh.furin.{role}{suffix}");
    let path = directory.join(format!("{name}.plist"));
    let domain = format!("gui/{}", unsafe { libc::geteuid() });
    let label = format!("{domain}/{name}");
    let loaded = launch(&["print", &label]).await?;
    let installed = path.try_exists()?;
    if installed && !matches!(action, Service::Status) {
        let bytes = crate::install::existing(&path)?.context("missing LaunchAgent plist")?;
        let plist = Plist::from_reader(std::io::Cursor::new(bytes))?;
        let config = plist
            .as_dictionary()
            .context("expected LaunchAgent dictionary")?;
        ensure!(
            config.get("Label").and_then(Plist::as_string) == Some(name.as_str())
                && config
                    .get("ProgramArguments")
                    .and_then(Plist::as_array)
                    .and_then(|a| a.get(1))
                    .and_then(Plist::as_string)
                    == Some(if role == "sense" { "serve" } else { "daemon" })
                && config
                    .get("EnvironmentVariables")
                    .and_then(Plist::as_dictionary)
                    .and_then(|env| env.get("FURIN_HOME"))
                    .and_then(Plist::as_string)
                    == root.to_str(),
            "existing LaunchAgent configuration differs at {}",
            path.display()
        );
    }
    match action {
        Service::Status => {
            Ok(json!({"label":name,"path":path,"installed":path.exists(),"loaded":loaded}))
        }
        Service::Uninstall => {
            if loaded {
                ensure!(
                    installed
                        && launch(&[
                            "bootout",
                            &domain,
                            path.to_str().context("invalid plist path")?
                        ])
                        .await?,
                    "launchctl bootout failed"
                );
            }
            if path.exists() {
                fs::remove_file(&path)?;
            }
            Ok(json!({"label":name,"path":path,"installed":false}))
        }
        Service::Install => {
            if loaded {
                ensure!(
                    path.is_file(),
                    "service label already loaded from another location"
                );
                return Ok(
                    json!({"label":name,"path":path,"installed":path.exists(),"loaded":true}),
                );
            }
            daemon::private_dir(root)?;
            let is_sense = role == "sense";
            let executable = if is_sense {
                helper(home)?
            } else {
                furin_cli::bundle::daemon_executable()?
            };
            let mut p = Dictionary::new();
            p.insert("Label".into(), name.clone().into());
            p.insert("RunAtLoad".into(), true.into());
            p.insert("KeepAlive".into(), true.into());
            p.insert(
                "ProgramArguments".into(),
                Plist::Array(vec![
                    executable
                        .to_str()
                        .context("invalid executable path")?
                        .into(),
                    (if is_sense { "serve" } else { "daemon" }).into(),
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
            if !is_sense {
                if let Ok(profile) = std::env::var("FURIN_CDP_PROFILE") {
                    env.insert("FURIN_CDP_PROFILE".into(), profile.into());
                }
            }
            p.insert("EnvironmentVariables".into(), Plist::Dictionary(env));
            if !installed {
                let mut bytes = Vec::new();
                Plist::Dictionary(p).to_writer_xml(&mut bytes)?;
                crate::install::owned_file(&path, &bytes, false)?;
            }
            if !is_sense {
                if let Ok(info) = daemon::call(root, "ping", json!({})).await {
                    if let Some(pid) = info["pid"].as_i64() {
                        ensure!(pid > 1, "invalid daemon PID");
                        unsafe { libc::kill(pid as i32, libc::SIGTERM) };
                    }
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
                if (if is_sense {
                    furin_sense_client::call(&root.join("sense.sock"), "ping", json!({})).await
                } else {
                    daemon::call(root, "ping", json!({})).await
                })
                .is_ok()
                {
                    return Ok(json!({"label":name,"path":path,"installed":true,"loaded":true}));
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            anyhow::bail!("installed but daemon did not start")
        }
    }
}
