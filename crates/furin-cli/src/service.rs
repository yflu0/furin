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
    if matches!(action, Service::RefreshPermissions) {
        return Ok(sense);
    }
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
    let mut reload = false;
    if installed && !matches!(action, Service::Status) {
        let bytes = crate::install::existing(&path)?.context("missing LaunchAgent plist")?;
        let plist = Plist::from_reader(std::io::Cursor::new(&bytes))?;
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
        if matches!(action, Service::Install | Service::Reinstall) {
            let mut updated = plist.clone();
            let env = updated
                .as_dictionary_mut()
                .unwrap()
                .get_mut("EnvironmentVariables")
                .unwrap()
                .as_dictionary_mut()
                .unwrap();
            let current = furin_core::process::tool_path()?;
            let mut dirs: Vec<_> = std::env::split_paths(&current).collect();
            if let Some(old) = env.get("PATH").and_then(Plist::as_string) {
                for dir in std::env::split_paths(old) {
                    if dir.is_absolute() && !dirs.contains(&dir) {
                        dirs.push(dir);
                    }
                }
            }
            let path_value = std::env::join_paths(dirs)?
                .into_string()
                .map_err(|_| anyhow::anyhow!("invalid PATH"))?;
            env.insert("PATH".into(), path_value.into());
            let reinstall = matches!(action, Service::Reinstall);
            if reinstall {
                let executable = if role == "sense" {
                    helper(home)?
                } else {
                    furin_cli::bundle::daemon_executable()?
                };
                let args = updated
                    .as_dictionary_mut()
                    .unwrap()
                    .get_mut("ProgramArguments")
                    .unwrap()
                    .as_array_mut()
                    .unwrap();
                args[0] = executable
                    .to_str()
                    .context("invalid executable path")?
                    .into();
            }
            if updated != plist || reinstall {
                let mut replacement = Vec::new();
                updated.to_writer_xml(&mut replacement)?;
                if loaded {
                    ensure!(
                        launch(&[
                            "bootout",
                            &domain,
                            path.to_str().context("invalid plist path")?
                        ])
                        .await?,
                        "launchctl reload failed"
                    );
                }
                crate::install::update(&path, false, |old| {
                    ensure!(
                        old == Some(bytes.as_slice()),
                        "LaunchAgent was concurrently modified"
                    );
                    Ok(replacement)
                })?;
                reload = loaded;
            }
        }
    }
    match action {
        Service::RefreshPermissions => {
            ensure!(
                role == "sense" && installed && loaded,
                "sense LaunchAgent is not installed and running"
            );
            let socket = root.join("sense.sock");
            let status = furin_sense_client::call(&socket, "status", json!({})).await?;
            if status["screen_recording"] == false {
                ensure!(
                    launch(&["kickstart", "-k", &label]).await?,
                    "could not restart sense LaunchAgent"
                );
                return tokio::time::timeout(Duration::from_secs(8), async {
                    loop {
                        if let Ok(status) =
                            furin_sense_client::call(&socket, "status", json!({})).await
                        {
                            return json!({"restarted":true,"permissions":status});
                        }
                        tokio::time::sleep(Duration::from_millis(120)).await;
                    }
                })
                .await
                .context("restarted helper did not become ready");
            }
            Ok(json!({"restarted":false,"permissions":status}))
        }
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
        Service::Install | Service::Reinstall => {
            if loaded && !reload {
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
                furin_core::process::tool_path()?
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("invalid PATH"))?
                    .into(),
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
