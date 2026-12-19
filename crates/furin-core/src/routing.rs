//! Resolve the watch owner's session while the registering client is still alive.
use crate::Wake;
use anyhow::{bail, Result};
use std::path::PathBuf;

pub fn resolve(target: Wake) -> Result<Wake> {
    resolve_with(target, |key| {
        std::env::var(key).ok().filter(|s| !s.is_empty())
    })
}
fn resolve_with(target: Wake, env: impl Fn(&str) -> Option<String>) -> Result<Wake> {
    let target = match target {
        Wake::Auto => {
            if let Some(session) = env("ORCA_AGENT_SESSION_ID") {
                Wake::Orca {
                    session,
                    command: None,
                    environment: None,
                }
            } else if let Some(session) = env("PASEO_AGENT_ID") {
                Wake::Paseo { session }
            } else if let Some(pane) = env("TMUX_PANE") {
                Wake::Tmux { pane }
            } else {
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
                ]
                .iter()
                .any(|key| env(key).is_some())
                    || env("TERM_PROGRAM").is_some_and(|v| {
                        [
                            "orca", "paseo", "herdr", "t3 code", "t3code", "vscode", "cursor",
                        ]
                        .contains(&v.to_lowercase().as_str())
                    });
                let Some(session) = env("CODEX_THREAD_ID").filter(|_| !wrapped) else {
                    bail!("no safe automatic wake destination; specify a target, use notify, or use furin wait");
                };
                Wake::Agent {
                    program: "codex".into(),
                    session,
                    cwd: std::env::current_dir()?,
                }
            }
        }
        other => other,
    };
    Ok(match target {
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
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert!(matches!(resolve(&entries).unwrap(), Wake::Orca { .. }));
        assert!(matches!(
            resolve(&entries[1..]).unwrap(),
            Wake::Paseo { .. }
        ));
        assert!(matches!(resolve(&entries[2..]).unwrap(), Wake::Tmux { .. }));
        assert!(matches!(
            resolve(&entries[3..]).unwrap(),
            Wake::Agent { .. }
        ));
        assert!(resolve(&[]).is_err());
        assert!(resolve(&[("CODEX_THREAD_ID", "c"), ("TERM_PROGRAM", "Herdr")]).is_err());
    }
}
