//! Per-user uninstall inventory. An alternate HOME must never reach the login
//! user's services, preferences, temporary directory, or agent configuration.
use crate::{
    bridge,
    install::{self, McpTarget, SkillTarget},
};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::{
    ffi::{CStr, OsStr},
    fs,
    io::{ErrorKind, Read},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{FileTypeExt, OpenOptionsExt},
        },
    },
    path::{Component, Path, PathBuf},
    process::Command,
    time::Duration,
};

fn account_home() -> Result<PathBuf> {
    let mut buf = vec![0; 16384];
    let mut pwd = std::mem::MaybeUninit::uninit();
    let mut result = std::ptr::null_mut();
    // getpwuid_r stores pw_dir in buf and initializes pwd only on success.
    unsafe {
        let rc = libc::getpwuid_r(
            libc::geteuid(),
            pwd.as_mut_ptr(),
            buf.as_mut_ptr(),
            buf.len(),
            &mut result,
        );
        ensure!(
            rc == 0 && !result.is_null(),
            "cannot determine login home directory"
        );
        Ok(PathBuf::from(OsStr::from_bytes(
            CStr::from_ptr((*result).pw_dir).to_bytes(),
        )))
    }
}

struct Inventory {
    home: PathBuf,
    login: bool,
    dry: bool,
    items: Vec<Value>,
}

impl Inventory {
    fn check_path(&self, path: &Path) -> Result<()> {
        ensure!(
            path.is_absolute() && !path.components().any(|c| c == Component::ParentDir),
            "unsafe cleanup path"
        );
        ensure!(
            self.login || path.starts_with(&self.home),
            "path is outside the isolated HOME"
        );
        for dir in path.ancestors().skip(1) {
            if dir == self.home {
                break;
            }
            // macOS aliases /var and /tmp. Explicit external paths may use these.
            if dir == Path::new("/var") || dir == Path::new("/tmp") {
                continue;
            }
            if let Some(meta) = metadata(dir)? {
                ensure!(
                    !meta.is_symlink(),
                    "parent is a symbolic link: {}",
                    dir.display()
                );
            }
        }
        Ok(())
    }
    fn item(&mut self, category: &str, path: &Path, action: impl FnOnce() -> Result<bool>) -> bool {
        let result = self.check_path(path).and_then(|_| action());
        let mut item = json!({"category":category, "path":path});
        let status = match result {
            Ok(true) if self.dry => "planned",
            Ok(true) => "removed",
            Ok(false) => "absent",
            Err(e) => {
                item["reason"] = json!(format!("{e:#}"));
                "failed"
            }
        };
        item["status"] = json!(status);
        self.items.push(item);
        status != "failed"
    }
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn remove(path: &Path, dry: bool) -> Result<bool> {
    let Some(meta) = metadata(path)? else {
        return Ok(false);
    };
    if !dry {
        if meta.is_dir() {
            fs::remove_dir_all(path)?;
        } else {
            fs::remove_file(path)?;
        }
    }
    Ok(true)
}

fn cli(path: &Path, dry: bool) -> Result<bool> {
    let Some(meta) = metadata(path)? else {
        return Ok(false);
    };
    let exe = std::env::current_exe()?.canonicalize()?;
    let owned = if meta.is_symlink() {
        let target = fs::read_link(path)?;
        target.ends_with("Furin.app/Contents/Resources/bin/furin")
            || path.canonicalize().ok().as_ref() == Some(&exe)
    } else {
        // Verify a copied CLI without ever executing an unknown user's program.
        meta.is_file()
            && meta.len() == fs::metadata(&exe)?.len()
            && fs::read(path)? == fs::read(exe)?
    };
    ensure!(owned, "existing file is not a verified Furin CLI");
    remove(path, dry)
}

fn service(
    path: &Path,
    label: &str,
    launchctl: Option<&Path>,
    dry: bool,
    roots: &mut BTreeSet<PathBuf>,
) -> Result<bool> {
    let plist = install::existing(path)?;
    if let Some(bytes) = &plist {
        let doc = plist::Value::from_reader(std::io::Cursor::new(bytes))?;
        ensure!(
            doc.as_dictionary()
                .and_then(|p| p.get("Label"))
                .and_then(plist::Value::as_string)
                == Some(label),
            "LaunchAgent label differs"
        );
        if let Some(root) = doc
            .as_dictionary()
            .and_then(|d| d.get("EnvironmentVariables"))
            .and_then(plist::Value::as_dictionary)
            .and_then(|d| d.get("FURIN_HOME"))
            .and_then(plist::Value::as_string)
        {
            roots.insert(PathBuf::from(root));
        }
    }
    let mut loaded = false;
    if let Some(launchctl) = launchctl {
        let target = format!("gui/{}/{label}", unsafe { libc::geteuid() });
        let out = Command::new(launchctl).args(["print", &target]).output()?;
        loaded = out.status.success();
        ensure!(
            loaded || out.status.code() == Some(113),
            "launchctl print: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        if loaded && !dry {
            let pid = String::from_utf8_lossy(&out.stdout)
                .lines()
                .find_map(|line| {
                    line.trim()
                        .strip_prefix("pid = ")?
                        .parse::<libc::pid_t>()
                        .ok()
                        .filter(|p| *p > 1)
                });
            let out = Command::new(launchctl)
                .args(["bootout", &target])
                .output()?;
            ensure!(
                out.status.success(),
                "launchctl bootout: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
            // bootout can return while the former service still holds its socket and lock.
            if let Some(pid) = pid {
                for _ in 0..20 {
                    if unsafe { libc::kill(pid, 0) } != 0 {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
    }
    if plist.is_some() && !dry {
        fs::remove_file(path)?;
    }
    Ok(loaded || plist.is_some())
}

fn preferences(path: &Path, login: bool, dry: bool) -> Result<bool> {
    if !login {
        ensure!(
            metadata(path)?.is_none_or(|m| m.is_file()),
            "unexpected preferences file type"
        );
        return remove(path, dry);
    }
    let exists = Command::new("/usr/bin/defaults")
        .args(["export", "sh.furin.app", "-"])
        .output()?;
    if !exists.status.success() {
        ensure!(
            metadata(path)?.is_none(),
            "could not read application preferences"
        );
        return Ok(false);
    }
    // defaults export emits an empty dictionary even for a missing domain.
    let doc = plist::Value::from_reader(std::io::Cursor::new(exists.stdout))?;
    if doc.as_dictionary().is_some_and(|d| d.is_empty()) && metadata(path)?.is_none() {
        return Ok(false);
    }
    if !dry {
        let out = Command::new("/usr/bin/defaults")
            .args(["delete", "sh.furin.app"])
            .output()?;
        ensure!(
            out.status.success(),
            "defaults delete: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(true)
}

fn manifest(path: &Path, dry: bool, roots: &mut BTreeSet<PathBuf>) -> Result<bool> {
    let Some(bytes) = install::existing(path)? else {
        return Ok(false);
    };
    let doc: Value = serde_json::from_slice(&bytes)?;
    let shim = doc["path"]
        .as_str()
        .map(Path::new)
        .context("missing native host path")?;
    ensure!(
        doc["name"] == "sh.furin.bridge"
            && doc["type"] == "stdio"
            && shim.is_absolute()
            && shim.ends_with("bridge-nm"),
        "native host manifest differs"
    );
    roots.insert(
        shim.parent()
            .context("missing native host directory")?
            .to_owned(),
    );
    remove(path, dry)
}

// A standalone daemon may have been started on demand, independently of launchd.
// Only signal the kernel-identified socket peer running a known Furin executable.
#[cfg(target_os = "macos")]
async fn stop_peer(root: &Path, socket: &str, dry: bool) -> Result<()> {
    let path = root.join(socket);
    let Some(meta) = metadata(&path)? else {
        return Ok(());
    };
    if !meta.file_type().is_socket() {
        return Ok(());
    }
    let Some((stream, pid, image)) = probe_peer(&path, identify_peer).await? else {
        return Ok(());
    };
    let exe = std::env::current_exe()?.canonicalize()?;
    let owned = image == exe
        || image == exe.with_file_name("furind")
        || [
            "Resources/bin/furin",
            "Resources/bin/furind",
            "MacOS/FurinSense",
        ]
        .iter()
        .any(|p| image.ends_with(Path::new("Furin.app/Contents").join(p)));
    ensure!(owned, "unrecognized process using {socket}");
    if !dry {
        if unsafe { libc::kill(pid, libc::SIGTERM) } != 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::ESRCH) {
                return Ok(());
            }
            return Err(err).with_context(|| format!("cannot stop process using {socket}"));
        }
        drop(stream);
        for _ in 0..100 {
            // A foreground daemon can remain as a zombie until its parent reaps it.
            // kill(pid, 0) succeeds in that state, but the executable is already gone.
            if process_image(pid).is_err_and(|e| e.raw_os_error() == Some(libc::ESRCH)) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        bail!("process using {socket} has not stopped");
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn identify_peer(stream: &tokio::net::UnixStream) -> std::io::Result<(libc::pid_t, PathBuf)> {
    use std::io::Error;
    let cred = stream.peer_cred()?;
    if cred.uid() != unsafe { libc::geteuid() } {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            "unexpected socket owner",
        ));
    }
    let pid = cred
        .pid()
        .filter(|pid| *pid > 1)
        .ok_or_else(|| Error::from_raw_os_error(libc::ESRCH))?;
    Ok((pid, process_image(pid)?))
}

#[cfg(target_os = "macos")]
fn process_image(pid: libc::pid_t) -> std::io::Result<PathBuf> {
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let len = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if len <= 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(PathBuf::from(OsStr::from_bytes(&buf[..len as usize])))
}

#[cfg(target_os = "macos")]
async fn probe_peer(
    path: &Path,
    mut identify: impl FnMut(&tokio::net::UnixStream) -> std::io::Result<(libc::pid_t, PathBuf)>,
) -> Result<Option<(tokio::net::UnixStream, libc::pid_t, PathBuf)>> {
    let mut retried = false;
    loop {
        let stream = match tokio::net::UnixStream::connect(path).await {
            Ok(stream) => stream,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
                return Ok(None)
            }
            Err(e) => return Err(e.into()),
        };
        match identify(&stream) {
            Ok((pid, image)) => return Ok(Some((stream, pid, image))),
            // The kernel can lose the peer between connect, peer_cred and proc_pidpath.
            Err(e)
                if !retried
                    && matches!(
                        e.raw_os_error(),
                        Some(
                            libc::ENOTCONN
                                | libc::ECONNRESET
                                | libc::EINVAL
                                | libc::ESRCH
                                | libc::EPIPE
                                | libc::ENOENT
                        )
                    ) =>
            {
                retried = true
            }
            Err(e) => return Err(e).context("cannot identify socket peer"),
        }
    }
}

fn gui_lock(report: &mut Inventory) {
    let tmp = if report.login {
        std::env::temp_dir()
    } else {
        report.home.join("tmp")
    };
    let path = tmp.join("sh.furin.settings.lock");
    let mut held = false;
    let dry = report.dry;
    report.item("lock", &path, || {
        let Some(meta) = metadata(&path)? else {
            return Ok(false);
        };
        ensure!(
            meta.is_file() && meta.len() == 0,
            "unexpected settings lock contents"
        );
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)?;
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() != ErrorKind::WouldBlock {
                return Err(e.into());
            }
            held = true;
            return Ok(false);
        }
        remove(&path, dry)
    });
    if held {
        report.items.last_mut().unwrap()["status"] = json!("deferred");
    }
}

fn custom_data(root: &Path) -> Result<Vec<PathBuf>> {
    // FURIN_HOME need not be dedicated to Furin. Recognize the vault first,
    // then enumerate only names that Store and the helpers actually create.
    let mut paths = vec![];
    let specs = root.join("specs");
    let database = root.join("state.db");
    if metadata(&root.join("specs.key"))?.is_some() || metadata(&root.join("state.db"))?.is_some() {
        ensure!(
            install::existing(&root.join("specs.key"))?.is_some_and(|b| b.len() == 32)
                && metadata(&database)?.is_some_and(|m| m.is_file())
                && metadata(&specs)?.is_some_and(|m| m.is_dir()),
            "custom FURIN_HOME lacks a recognizable Furin store"
        );
        let mut header = [0; 16];
        fs::File::open(database)?.read_exact(&mut header)?;
        ensure!(
            &header == b"SQLite format 3\0",
            "unexpected custom database format"
        );
        for name in [
            "state.db",
            "state.db-wal",
            "state.db-shm",
            "specs.key",
            "daemon.lock",
            "sense.lock",
            "browser.lock",
            "furin.sock",
            "sense.sock",
            "browser.sock",
        ] {
            let path = root.join(name);
            if let Some(m) = metadata(&path)? {
                ensure!(!m.is_dir(), "unexpected directory at {}", path.display());
                paths.push(path);
            }
        }
        for entry in fs::read_dir(root.join("specs"))? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && entry
                    .file_name()
                    .to_str()
                    .and_then(|n| n.strip_prefix("w_"))
                    .is_some_and(|id| {
                        id.len() == 26 && id.bytes().all(|b| b.is_ascii_alphanumeric())
                    })
            {
                paths.push(entry.path());
            }
        }
        paths.push(specs);
    }
    let shim = root.join("bridge-nm");
    if install::existing(&shim)?.is_some_and(|b| {
        b.starts_with(b"#!/bin/sh\nexport FURIN_HOME=") && b.ends_with(b" bridge-nm \"$@\"\n")
    }) {
        paths.push(shim);
    }
    let chrome = root.join("chrome");
    if metadata(&chrome)?.is_some_and(|m| m.is_dir()) {
        let start = paths.len();
        for (name, bytes) in crate::bridge::ASSETS {
            let path = chrome.join(name);
            if install::existing(&path)?.as_deref() == Some(bytes) {
                paths.push(path);
            }
        }
        if paths.len() > start {
            paths.push(chrome);
        }
    }
    Ok(paths)
}

pub async fn run(state: &Path, dry: bool) -> Result<(Value, u8)> {
    let home = PathBuf::from(std::env::var_os("HOME").context("missing HOME")?);
    ensure!(
        home.is_absolute() && home.parent().is_some(),
        "invalid HOME"
    );
    let login = home.canonicalize()? == account_home()?.canonicalize()?;
    let mut report = Inventory {
        home: home.clone(),
        login,
        dry,
        items: Vec::new(),
    };
    let default_state = home.join(".furin");
    let mut roots = BTreeSet::from([default_state.clone(), state.to_owned()]);
    let mut stopped = true;
    for label in ["sh.furin.daemon", "sh.furin.sense"] {
        let path = home
            .join("Library/LaunchAgents")
            .join(format!("{label}.plist"));
        stopped &= report.item("services", &path, || {
            service(
                &path,
                label,
                login.then(|| Path::new("/bin/launchctl")),
                dry,
                &mut roots,
            )
        });
    }
    for target in SkillTarget::CLIENTS {
        let dir = target.root(&home).join("skills/furin");
        report.item("skills", &dir.join("SKILL.md"), || {
            install::remove_skill(&dir, dry)
        });
    }
    for target in McpTarget::CLIENTS {
        for path in target.config_paths(&home) {
            report.item("mcp", &path, || install::remove_server(target, &path, dry));
        }
    }
    let host = bridge::manifest_path(&home);
    // The installer defaults to Chrome. Its --dir option can also target the
    // conventional NativeMessagingHosts folder of another Chromium browser.
    let support = home.join("Library/Application Support");
    let browsers = [
        "Chromium",
        "Arc",
        "Arc/User Data",
        "BraveSoftware/Brave-Browser",
        "Microsoft Edge",
    ];
    let host_name = host.file_name().context("missing manifest name")?;
    for path in std::iter::once(host.clone()).chain(browsers.iter().map(|browser| {
        support
            .join(browser)
            .join("NativeMessagingHosts")
            .join(host_name)
    })) {
        report.item("browser", &path, || manifest(&path, dry, &mut roots));
    }
    let link = home.join(".local/bin/furin");
    report.item("cli", &link, || cli(&link, dry));
    for root in &roots {
        let root = root.as_path();
        let result = async {
            report.check_path(root)?;
            let Some(meta) = metadata(root)? else {
                return Ok(false);
            };
            ensure!(stopped, "stop background services before removing data");
            let custom = (root != default_state)
                .then(|| {
                    ensure!(
                        meta.is_dir() && !home.starts_with(root),
                        "unsafe custom state directory"
                    );
                    custom_data(root)
                })
                .transpose()?;
            if custom.as_ref().is_some_and(Vec::is_empty) {
                return Ok(false);
            }
            if meta.is_dir() {
                #[cfg(target_os = "macos")]
                for name in ["furin.sock", "sense.sock", "browser.sock"] {
                    stop_peer(root, name, dry).await?;
                }
            }
            let mut locks = Vec::new();
            if meta.is_dir() && !dry {
                for name in ["daemon.lock", "sense.lock", "browser.lock"] {
                    let path = root.join(name);
                    if metadata(&path)?.is_some_and(|m| m.is_file()) {
                        let file = fs::OpenOptions::new()
                            .read(true)
                            .custom_flags(libc::O_NOFOLLOW)
                            .open(path)?;
                        ensure!(
                            unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) }
                                == 0,
                            "a process still holds {name}"
                        );
                        locks.push(file);
                    }
                }
            }
            if let Some(paths) = custom {
                if !dry {
                    for path in paths {
                        if metadata(&path)?.is_some_and(|m| m.is_dir()) {
                            if fs::read_dir(&path)?.next().is_none() {
                                fs::remove_dir(path)?;
                            }
                        } else {
                            fs::remove_file(&path).or_else(|e| {
                                if e.kind() == ErrorKind::NotFound {
                                    Ok(())
                                } else {
                                    Err(e)
                                }
                            })?;
                        }
                    }
                    if fs::read_dir(root)?.next().is_none() {
                        fs::remove_dir(root)?;
                    }
                }
                Ok(true)
            } else {
                remove(root, dry)
            }
        }
        .await;
        report.item("data", root, || result);
    }
    for rel in [
        "Library/Caches/sh.furin.app",
        "Library/Caches/FurinSense",
        "Library/Saved Application State/sh.furin.app.savedState",
        "Library/HTTPStorages/sh.furin.app",
    ] {
        let path = home.join(rel);
        report.item("data", &path, || remove(&path, dry));
    }
    gui_lock(&mut report);
    let prefs = home.join("Library/Preferences/sh.furin.app.plist");
    report.item("preferences", &prefs, || preferences(&prefs, login, dry));
    let failed = report
        .items
        .iter()
        .filter(|i| i["status"] == "failed")
        .count();
    Ok((
        json!({"dry_run":dry,"items":report.items,"failed":failed}),
        if failed == 0 { 0 } else { 3 },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn loaded_service_preview_and_bootout_failure_preserve_plist() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent.plist");
        let label = "sh.furin.daemon";
        fs::write(&path,format!("<plist version=\"1.0\"><dict><key>Label</key><string>{label}</string></dict></plist>")).unwrap();
        let command = dir.path().join("launchctl");
        fs::write(&command,"#!/bin/sh\ncase \"$1\" in print) exit 0;; bootout) echo 'fixture failure' >&2; exit 5;; esac\n").unwrap();
        fs::set_permissions(&command, fs::Permissions::from_mode(0o700)).unwrap();
        let mut roots = BTreeSet::new();
        assert!(service(&path, label, Some(&command), true, &mut roots).unwrap());
        assert!(path.exists());
        assert!(service(&path, label, Some(&command), false, &mut roots)
            .unwrap_err()
            .to_string()
            .contains("fixture failure"));
        assert!(path.exists());
        fs::write(&command, format!("#!/bin/sh\ncase \"$1:$2\" in print:gui/*/{label}|bootout:gui/*/{label}) exit 0;; *) exit 5;; esac\n")).unwrap();
        assert!(service(&path, label, Some(&command), false, &mut roots).unwrap());
        assert!(!path.exists());
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn disappearing_peer_is_reprobed_before_cleanup() {
        use std::os::unix::net::UnixListener;
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let path = dir.path().join("furin.sock");
        for errno in [
            libc::ENOTCONN,
            libc::ECONNRESET,
            libc::EINVAL,
            libc::ESRCH,
            libc::EPIPE,
        ] {
            let mut listener = Some(UnixListener::bind(&path).unwrap());
            let result = probe_peer(&path, |_| {
                drop(listener.take().unwrap());
                Err(std::io::Error::from_raw_os_error(errno))
            })
            .await
            .unwrap();
            assert!(result.is_none());
            fs::remove_file(&path).unwrap();
        }
        let _listener = UnixListener::bind(&path).unwrap();
        let mut probes = 0;
        let result = probe_peer(&path, |_| {
            probes += 1;
            Err(std::io::Error::from_raw_os_error(libc::ESRCH))
        })
        .await;
        assert_eq!(probes, 2);
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("cannot identify socket peer"));
    }

    #[test]
    fn cli_copy_and_links_must_identify_furin() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("furin");
        std::os::unix::fs::symlink("other", &link).unwrap();
        assert!(cli(&link, false).is_err());
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("other"));
        fs::remove_file(&link).unwrap();
        fs::copy(std::env::current_exe().unwrap(), &link).unwrap();
        assert!(cli(&link, true).unwrap() && link.exists());
        assert!(cli(&link, false).unwrap() && !link.exists());
    }
}
