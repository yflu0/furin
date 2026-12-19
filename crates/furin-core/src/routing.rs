//! Resolve the watch owner's session while the registering client is still alive.
use crate::Wake;
use anyhow::{bail, Result};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub fn resolve(target: Wake) -> Result<Wake> {
    resolve_with(target, |key| {
        std::env::var(key).ok().filter(|s| !s.is_empty())
    })
}
fn resolve_with(target: Wake, env: impl Fn(&str) -> Option<String>) -> Result<Wake> {
    if matches!(target, Wake::Auto) {
        let primary = if let Some(session) = env("ORCA_AGENT_SESSION_ID") {
            Some(Wake::Orca {
                session,
                command: None,
                environment: None,
            })
        } else if let Some(session) = env("PASEO_AGENT_ID") {
            Some(Wake::Paseo { session })
        } else if let Some(pane) = env("TMUX_PANE") {
            Some(Wake::Tmux { pane, socket: None })
        } else if let Some(pane) = env("WEZTERM_PANE") {
            Some(Wake::Wezterm { pane, socket: None })
        } else if let (Some(window), Some(listen_on)) =
            (env("KITTY_WINDOW_ID"), env("KITTY_LISTEN_ON"))
        {
            Some(Wake::Kitty {
                window,
                listen_on: Some(listen_on),
            })
        } else {
            env("ITERM_SESSION_ID").map(|session| Wake::Iterm2 { session })
        };
        let cwd = std::env::current_dir()?;
        if let Some(primary) = primary {
            // A transcript recently touched by another agent in this directory is
            // not an identity for the agent under a live pane.
            let fallback_wake = standalone(&cwd, &env, false).unwrap_or(Wake::Notify);
            return Ok(Wake::Live {
                primary: Box::new(bind(primary, &env)),
                fallback_wake: Box::new(fallback_wake),
            });
        }
        let wrapped = [
            "ORCA_CLI_COMMAND",
            "ORCA_ENVIRONMENT",
            "ORCA_TERMINAL_HANDLE",
            "PASEO_SESSION_ID",
            "PASEO_HOME",
            "HERDR_SESSION_ID",
            "HERDR_PANE_ID",
            "HERDR_SOCKET",
            "T3CODE_SESSION_ID",
            "T3CODE_THREAD_ID",
            "T3_CODE_SESSION_ID",
            "CURSOR_TRACE_ID",
            "ANTIGRAVITY_AGENT",
        ]
        .iter()
        .any(|key| env(key).is_some())
            || env("TERM_PROGRAM").is_some_and(|v| {
                [
                    "orca",
                    "paseo",
                    "herdr",
                    "t3 code",
                    "t3code",
                    "vscode",
                    "cursor",
                    "antigravity",
                ]
                .contains(&v.to_lowercase().as_str())
            });
        return Ok(if wrapped {
            Wake::Notify
        } else {
            standalone(&cwd, &env, true).unwrap_or(Wake::Notify)
        });
    }
    Ok(bind(target, &env))
}

fn bind(target: Wake, env: &impl Fn(&str) -> Option<String>) -> Wake {
    match target {
        Wake::Orca {
            session,
            command,
            environment,
        } => Wake::Orca {
            session,
            command: command.or_else(|| env("ORCA_CLI_COMMAND").map(PathBuf::from)),
            environment: environment
                .or_else(|| env("ORCA_ENVIRONMENT"))
                .filter(|v| v != "local"),
        },
        Wake::Tmux { pane, socket } => Wake::Tmux {
            pane,
            socket: socket
                .or_else(|| env("TMUX").and_then(|s| s.rsplitn(3, ',').nth(2).map(str::to_owned))),
        },
        Wake::Wezterm { pane, socket } => Wake::Wezterm {
            pane,
            socket: socket.or_else(|| env("WEZTERM_UNIX_SOCKET")),
        },
        Wake::Kitty { window, listen_on } => Wake::Kitty {
            window,
            listen_on: listen_on.or_else(|| env("KITTY_LISTEN_ON")),
        },
        Wake::Iterm2 { session } => Wake::Iterm2 {
            session: session.rsplit(':').next().unwrap_or(&session).into(),
        },
        other => other,
    }
}

fn standalone(
    cwd: &Path,
    env: &impl Fn(&str) -> Option<String>,
    discover_pi: bool,
) -> Result<Wake> {
    for (program, key) in [
        ("codex", "CODEX_THREAD_ID"),
        ("claude", "CLAUDE_CODE_SESSION_ID"),
        ("claude", "CLAUDE_SESSION_ID"),
    ] {
        if let Some(session) = env(key) {
            return Ok(Wake::Agent {
                program: program.into(),
                session,
                cwd: cwd.into(),
            });
        }
    }
    if env("CLAUDECODE").is_some() {
        let registry = env("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| env("HOME").map(|home| PathBuf::from(home).join(".claude")));
        if let Some(session) = registry.and_then(|dir| active_claude_session(&dir, cwd)) {
            return Ok(Wake::Agent {
                program: "claude".into(),
                session,
                cwd: cwd.into(),
            });
        }
        bail!("could not identify a unique active Claude session; specify claude:<session-id> or use notify");
    }
    if let Some(path) = env("PI_SESSION_FILE").map(PathBuf::from) {
        if path.is_absolute() && pi_session_cwd(&path).is_some() {
            return Ok(Wake::Agent {
                program: "pi".into(),
                session: path.to_string_lossy().into_owned(),
                cwd: cwd.into(),
            });
        }
        bail!("the active Pi session file is unavailable; specify a target or use notify");
    }
    let agent_dir = env("PI_CODING_AGENT_DIR")
        .map(PathBuf::from)
        .or_else(|| env("HOME").map(|home| PathBuf::from(home).join(".pi/agent")));
    if let Some(session) = env("OPENCODE_SESSION_ID") {
        return Ok(Wake::Agent {
            program: "opencode".into(),
            session,
            cwd: cwd.into(),
        });
    }
    if let Some(file) = agent_dir
        .filter(|_| discover_pi || env("PI_CODING_AGENT_DIR").is_some())
        .and_then(|dir| pi_session(&dir, cwd, env("PWD")))
    {
        return Ok(Wake::Agent {
            program: "pi".into(),
            session: file.to_string_lossy().into_owned(),
            cwd: cwd.into(),
        });
    }
    bail!("no safe automatic wake destination; specify a target, use notify, or use furin wait")
}

fn active_claude_session(config: &Path, cwd: &Path) -> Option<String> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Registration {
        pid: i32,
        session_id: String,
        cwd: PathBuf,
    }
    let cwd = cwd.canonicalize().ok()?;
    let mut selected = None;
    for entry in fs::read_dir(config.join("sessions")).ok()?.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "json")
            || !entry.file_type().is_ok_and(|t| t.is_file())
        {
            continue;
        }
        let Ok(file) = fs::File::open(&path) else {
            continue;
        };
        let Ok(row) = serde_json::from_reader::<_, Registration>(file.take(16_384)) else {
            continue;
        };
        if row.pid <= 0
            || path.file_stem()?.to_str()?.parse::<i32>().ok() != Some(row.pid)
            || row.cwd.canonicalize().ok().as_ref() != Some(&cwd)
            || row.session_id.is_empty()
        {
            continue;
        }
        // Signal zero checks liveness without delivering a signal.
        if unsafe { libc::kill(row.pid, 0) } == 0 && selected.replace(row.session_id).is_some() {
            return None;
        }
    }
    selected
}

fn pi_project_key(cwd: &Path) -> String {
    format!(
        "--{}--",
        cwd.to_string_lossy()
            .trim_start_matches('/')
            .replace(['/', '\\', ':'], "-")
    )
}

// Pi puts its session header on the first line. Bound the read even for a malformed file.
fn pi_session_cwd(path: &Path) -> Option<PathBuf> {
    #[derive(serde::Deserialize)]
    struct Header {
        r#type: String,
        cwd: PathBuf,
    }
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut line = String::new();
    BufReader::new(fs::File::open(path).ok()?.take(16_384))
        .read_line(&mut line)
        .ok()?;
    let header: Header = serde_json::from_str(&line).ok()?;
    (header.r#type == "session").then_some(header.cwd)
}

fn pi_session(agent_dir: &Path, cwd: &Path, pwd: Option<String>) -> Option<PathBuf> {
    let root = cwd.canonicalize().ok()?;
    let mut aliases = vec![root.clone(), cwd.to_owned()];
    if let Ok(suffix) = root.strip_prefix("/private/tmp") {
        aliases.push(Path::new("/tmp").join(suffix));
    }
    if let Some(logical) = pwd.map(PathBuf::from) {
        if logical.canonicalize().ok().as_ref() == Some(&root) {
            aliases.push(logical);
        }
    }
    aliases.sort();
    aliases.dedup();
    let now = SystemTime::now();
    // Pi's encoded directory names can collide. Verify the project in the session
    // header before choosing among fresh transcripts. Never read conversation turns.
    let mut candidates = Vec::new();
    for project in aliases {
        let dir = agent_dir.join("sessions").join(pi_project_key(&project));
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|ext| ext != "jsonl")
                || !entry.file_type().is_ok_and(|t| t.is_file())
            {
                continue;
            }
            let Some(time) = entry.metadata().ok().and_then(|m| m.modified().ok()) else {
                continue;
            };
            if !now
                .duration_since(time)
                .is_ok_and(|age| age <= Duration::from_secs(1800))
            {
                continue;
            }
            if pi_session_cwd(&path)
                .and_then(|cwd| cwd.canonicalize().ok())
                .as_ref()
                == Some(&root)
            {
                candidates.push((time, path));
            }
        }
    }
    candidates
        .into_iter()
        .max()
        .and_then(|(_, path)| path.canonicalize().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn primary(wake: Wake) -> Wake {
        match wake {
            Wake::Live { primary, .. } => *primary,
            w => w,
        }
    }
    #[test]
    fn live_terminals_keep_their_endpoints_and_capture_an_independent_fallback() {
        let entries = [
            ("WEZTERM_PANE", "2"),
            ("KITTY_WINDOW_ID", "4"),
            ("KITTY_LISTEN_ON", "unix:/tmp/test-control"),
            ("ITERM_SESSION_ID", "w0t0p0:abc-42"),
            ("CODEX_THREAD_ID", "thread"),
        ];
        for (index, kind) in [(0, "wezterm"), (1, "kitty"), (3, "iterm2")] {
            let resolved = resolve_with(Wake::Auto, |key| {
                entries[index..]
                    .iter()
                    .find(|e| e.0 == key)
                    .map(|e| e.1.into())
            })
            .unwrap();
            let plan = serde_json::to_value(resolved).unwrap();
            assert_eq!(plan["primary"]["kind"], kind);
            assert_eq!(plan["fallback_wake"]["session"], "thread");
            if kind == "kitty" {
                assert_eq!(plan["primary"]["listen_on"], "unix:/tmp/test-control");
            }
            if kind == "iterm2" {
                assert_eq!(plan["primary"]["session"], "abc-42");
            }
        }
        let no_socket = resolve_with(Wake::Auto, |key| {
            (key == "KITTY_WINDOW_ID").then(|| "4".into())
        })
        .unwrap();
        assert!(matches!(no_socket, Wake::Notify));
    }
    #[test]
    fn pi_chooses_recent_project_transcript_across_temp_aliases() {
        let scratch = tempfile::tempdir_in("/tmp").unwrap();
        let cwd = scratch.path();
        let root = cwd.canonicalize().unwrap();
        assert_eq!(
            pi_project_key(Path::new("/tmp/foo:bar/baz")),
            "--tmp-foo-bar-baz--"
        );
        let dir = scratch.path().join("sessions").join(pi_project_key(cwd));
        fs::create_dir_all(&dir).unwrap();
        let header = serde_json::json!({"type":"session","cwd":cwd}).to_string();
        let old = dir.join("older.jsonl");
        fs::write(&old, &header).unwrap();
        fs::File::open(&old)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(3600))
            .unwrap();
        assert!(pi_session(scratch.path(), &root, None).is_none());
        // Both transcripts are now fresh; the newest matching project must win.
        fs::File::open(&old)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
        let file = dir.join("active.jsonl");
        fs::write(&file, &header).unwrap();
        fs::write(dir.join("wrong.jsonl"), r#"{"type":"session","cwd":"/"}"#).unwrap();
        assert_eq!(
            pi_session(scratch.path(), &root, None),
            Some(file.canonicalize().unwrap())
        );
    }

    #[test]
    fn outer_session_takes_priority_over_real_pi_directory() {
        let scratch = tempfile::tempdir().unwrap();
        let cwd = std::env::current_dir().unwrap();
        let dir = scratch.path().join("sessions").join(pi_project_key(&cwd));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("current.jsonl"),
            serde_json::json!({"type":"session","cwd":cwd}).to_string(),
        )
        .unwrap();
        let resolve = |key: &str| {
            resolve_with(Wake::Auto, |name| {
                if name == "PI_CODING_AGENT_DIR" {
                    Some(scratch.path().display().to_string())
                } else if name == key {
                    Some("example".into())
                } else {
                    None
                }
            })
        };
        assert!(matches!(resolve("").unwrap(), Wake::Agent {program,..} if program == "pi"));
        assert!(matches!(
            primary(resolve("ORCA_AGENT_SESSION_ID").unwrap()),
            Wake::Orca { .. }
        ));
        assert!(matches!(
            primary(resolve("PASEO_AGENT_ID").unwrap()),
            Wake::Paseo { .. }
        ));
        assert!(matches!(
            primary(resolve("TMUX_PANE").unwrap()),
            Wake::Tmux { .. }
        ));
        assert!(
            matches!(resolve("CODEX_THREAD_ID").unwrap(), Wake::Agent {program,..} if program == "codex")
        );
        assert!(
            matches!(resolve("CLAUDE_SESSION_ID").unwrap(), Wake::Agent {program,..} if program == "claude")
        );
        assert!(matches!(resolve("HERDR_SESSION_ID").unwrap(), Wake::Notify));
        assert!(matches!(resolve("CLAUDECODE").unwrap(), Wake::Notify));
    }

    #[test]
    fn pi_runtime_file_can_live_outside_the_default_directory() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("named.jsonl");
        fs::write(
            &path,
            serde_json::json!({"type":"session","cwd":scratch.path()}).to_string(),
        )
        .unwrap();
        let result = standalone(
            scratch.path(),
            &|k| (k == "PI_SESSION_FILE").then(|| path.display().to_string()),
            true,
        )
        .unwrap();
        assert!(
            matches!(result, Wake::Agent {program,session,..} if program=="pi" && Path::new(&session)==path)
        );
    }
    #[test]
    fn claude_uses_live_registration_for_the_same_project() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("sessions");
        fs::create_dir(&dir).unwrap();
        let pid = std::process::id();
        fs::write(
            dir.join(format!("{pid}.json")),
            serde_json::json!({"pid":pid,"cwd":home.path(),"sessionId":"current"}).to_string(),
        )
        .unwrap();
        assert_eq!(
            active_claude_session(home.path(), home.path()).as_deref(),
            Some("current")
        );
        assert!(active_claude_session(home.path(), &dir).is_none());
    }
    #[test]
    fn auto_uses_outer_session_or_fails_closed() {
        let entries = [
            ("ORCA_AGENT_SESSION_ID", "a"),
            ("PASEO_AGENT_ID", "b"),
            ("TMUX_PANE", "%1"),
            ("CODEX_THREAD_ID", "c"),
        ];
        let resolve = |entries: &[(&str, &str)]| {
            resolve_with(Wake::Auto, |key| {
                entries.iter().find(|e| e.0 == key).map(|e| e.1.into())
            })
        };
        assert!(matches!(
            primary(resolve(&entries).unwrap()),
            Wake::Orca { .. }
        ));
        assert!(matches!(
            primary(resolve(&entries[1..]).unwrap()),
            Wake::Paseo { .. }
        ));
        assert!(matches!(
            primary(resolve(&entries[2..]).unwrap()),
            Wake::Tmux { .. }
        ));
        assert!(matches!(
            resolve(&entries[3..]).unwrap(),
            Wake::Agent { .. }
        ));
        assert!(matches!(resolve(&[]).unwrap(), Wake::Notify));
        assert!(matches!(
            resolve(&[("CODEX_THREAD_ID", "c"), ("TERM_PROGRAM", "Herdr")]).unwrap(),
            Wake::Notify
        ));
    }
}
