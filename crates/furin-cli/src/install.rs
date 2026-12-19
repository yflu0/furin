//! Idempotent client installers. An existing, different furin entry belongs to the user.
use anyhow::{bail, ensure, Context, Result};
use clap::{Subcommand, ValueEnum};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use toml_edit::{Array, DocumentMut, Item, Table};

const SKILL: &str = include_str!("../../../skills/furin/SKILL.md");

#[derive(Subcommand)]
pub enum SkillAction {
    Install(SkillOptions),
    Status(SkillOptions),
    Uninstall(SkillOptions),
}
#[derive(clap::Args)]
pub struct SkillOptions {
    #[arg(long, value_enum)]
    target: Option<SkillTarget>,
    /// Override the skills directory.
    #[arg(long)]
    dir: Option<PathBuf>,
    #[arg(long)]
    dry_run: bool,
}
#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum SkillTarget {
    Claude,
    Codex,
    Agy,
    Pi,
    Omp,
    Opencode,
    #[value(alias = "grok-build")]
    Cursor,
    #[value(alias = "agents")]
    Other,
    All,
}
#[derive(Subcommand)]
pub enum McpAction {
    Install(McpOptions),
    Status(McpOptions),
    Uninstall(McpOptions),
}
#[derive(clap::Args)]
pub struct McpOptions {
    #[arg(long, value_enum)]
    target: Option<McpTarget>,
    /// Override the client configuration path.
    #[arg(long)]
    config: Option<PathBuf>,
    #[arg(long)]
    dry_run: bool,
}
#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum McpTarget {
    Claude,
    Codex,
    Agy,
    Pi,
    Omp,
    Opencode,
    #[value(alias = "grok-build")]
    Cursor,
    #[value(alias = "agents")]
    Other,
    Json,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Install,
    Status,
    Uninstall,
}

fn config_home(home: &Path) -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"))
}

fn home() -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os("HOME").context("missing HOME")?,
    ))
}
pub fn cli_link() -> Result<Value> {
    use std::os::unix::fs::symlink;
    let dir = home()?.join(".local/bin");
    fs::create_dir_all(&dir)?;
    let target = std::env::current_exe()?.canonicalize()?;
    let path = dir.join("furin");
    match fs::read_link(&path) {
        Ok(old) if old == target => {}
        Ok(old) => {
            ensure!(
                old.ends_with("Furin.app/Contents/Resources/bin/furin"),
                "existing link points to another program"
            );
            let staging = tempfile::tempdir_in(&dir)?;
            let replacement = staging.path().join("furin");
            symlink(target, &replacement)?;
            fs::rename(replacement, &path)?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => symlink(target, &path)?,
        Err(_) => bail!("existing CLI path is not a symbolic link"),
    }
    Ok(json!({"path":path}))
}

fn codex_home(home: &Path) -> PathBuf {
    std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"))
}

pub fn existing(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(m) => {
            ensure!(m.is_file(), "expected a regular file at {}", path.display());
            Ok(Some(fs::read(path)?))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

// Lock the containing directory across read, merge and rename so parallel
// installers preserve one another's entries. A preview never creates files.
pub fn update(
    path: &Path,
    dry: bool,
    merge: impl FnOnce(Option<&[u8]>) -> Result<Vec<u8>>,
) -> Result<Value> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let _guard = if dry {
        None
    } else {
        fs::create_dir_all(parent)?;
        Some(lock_dir(parent)?)
    };
    let old = existing(path)?;
    let new = merge(old.as_deref())?;
    let changed = old.as_ref() != Some(&new);
    if changed && !dry {
        let mut temp = NamedTempFile::new_in(parent)?;
        if old.is_some() {
            temp.as_file()
                .set_permissions(fs::metadata(path)?.permissions())?;
        }
        temp.write_all(&new)?;
        temp.as_file().sync_all()?;
        temp.persist(path)?;
    }
    Ok(json!({"path":path,"changed":changed,"dry_run":dry}))
}

pub fn owned_file(path: &Path, bytes: &[u8], dry: bool) -> Result<Value> {
    update(path, dry, |old| {
        ensure!(
            old.is_none_or(|v| v == bytes),
            "existing contents differ at {}",
            path.display()
        );
        Ok(bytes.to_vec())
    })
}

impl SkillTarget {
    const CLIENTS: [Self; 8] = [
        Self::Claude,
        Self::Codex,
        Self::Agy,
        Self::Pi,
        Self::Omp,
        Self::Opencode,
        Self::Cursor,
        Self::Other,
    ];
    fn root(self, h: &Path) -> PathBuf {
        match self {
            Self::Claude => h.join(".claude"),
            Self::Codex => codex_home(h),
            Self::Opencode => config_home(h).join("opencode"),
            Self::Pi => std::env::var_os("PI_CODING_AGENT_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| h.join(".pi/agent")),
            Self::Other => h.join(".agents"),
            Self::Agy => h.join(".gemini/config"),
            Self::Omp => h.join(".omp/agent"),
            Self::Cursor => h.join(".cursor"),
            Self::All => unreachable!(),
        }
    }
    fn detected(self, h: &Path) -> bool {
        use std::os::unix::fs::PermissionsExt;
        if self.root(h).is_dir() {
            return true;
        }
        let extra = match self {
            Self::Claude => h.join(".claude.json").exists(),
            Self::Agy => h.join(".gemini/antigravity").is_dir(),
            Self::Omp => h.join(".omp").is_dir(),
            Self::Cursor => {
                h.join(".grok").is_dir()
                    || Path::new("/Applications/Cursor.app").is_dir()
                    || Path::new("/Applications/Grok Build.app").is_dir()
            }
            _ => false,
        };
        if self == Self::Other {
            return false;
        }
        let command = label(self);
        extra
            || std::env::var_os("PATH").is_some_and(|path| {
                std::env::split_paths(&path).any(|dir| {
                    let executable = |name: &str| {
                        fs::metadata(dir.join(name))
                            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                    };
                    executable(&command) || (self == Self::Cursor && executable("grok"))
                })
            })
    }
}

fn label(target: impl ValueEnum) -> String {
    target.to_possible_value().unwrap().get_name().into()
}

fn lock_dir(path: &Path) -> Result<fs::File> {
    use std::os::fd::AsRawFd;
    let guard = fs::File::open(path)?;
    ensure!(
        unsafe { libc::flock(guard.as_raw_fd(), libc::LOCK_EX) } == 0,
        "cannot lock installation directory"
    );
    Ok(guard)
}

// Allow updates to unmodified skills shipped in earlier desktop images.
fn owned_skill(bytes: &[u8]) -> bool {
    bytes == SKILL.as_bytes()
        || matches!(
            furin_core::fingerprint(bytes).as_str(),
            "ab1acaa3cdd96b739ff8383f517170fd593174138dcaf5a41b50697ec6296352"
                | "54802f17aa2f03da7415bf0a65b7d881803a1cf51ce1e55892d3164eb32ffec2"
                | "7b9cb34e8578f660741938084ee123a5f2c7bedd83c77049d6ce00112f65a8ca"
        )
}

fn skill_state(directory: &Path) -> Result<&'static str> {
    if let Ok(metadata) = fs::symlink_metadata(directory) {
        ensure!(
            metadata.is_dir(),
            "expected directory at {}",
            directory.display()
        );
    }
    Ok(match existing(&directory.join("SKILL.md"))? {
        Some(data) if owned_skill(&data) => "connected",
        Some(_) => "conflict",
        None => "disconnected",
    })
}

pub fn skill(action: SkillAction) -> Result<Value> {
    let (op, opts) = match action {
        SkillAction::Install(o) => (Action::Install, o),
        SkillAction::Status(o) => (Action::Status, o),
        SkillAction::Uninstall(o) => (Action::Uninstall, o),
    };
    let h = home()?;
    let default = if op == Action::Status {
        SkillTarget::All
    } else {
        SkillTarget::Other
    };
    let target = opts.target.unwrap_or(default);
    let targets = if target == SkillTarget::All {
        &SkillTarget::CLIENTS[..]
    } else {
        std::slice::from_ref(&target)
    };
    if targets.len() > 1 && op != Action::Status {
        for client in targets {
            let root = opts
                .dir
                .clone()
                .unwrap_or_else(|| client.root(&h).join("skills"));
            ensure!(
                skill_state(&root.join("furin"))? != "conflict",
                "existing skill differs at {}",
                root.display()
            );
        }
    }
    let mut files = Vec::new();
    for &client in targets {
        let base = client.root(&h);
        let root = opts.dir.clone().unwrap_or_else(|| base.join("skills"));
        let dir = root.join("furin");
        let path = dir.join("SKILL.md");
        if files.iter().any(|f: &Value| f["path"] == json!(path)) && op != Action::Status {
            continue;
        }
        let detected = client.detected(&h);
        let mut changed = false;
        let state = if op == Action::Status {
            skill_state(&dir).unwrap_or("conflict")
        } else {
            if op == Action::Install && !opts.dry_run {
                fs::create_dir_all(&root)?;
            }
            let _lock = if root.exists() && !opts.dry_run {
                Some(lock_dir(&root)?)
            } else {
                None
            };
            let state = skill_state(&dir)?;
            ensure!(
                state != "conflict",
                "existing contents differ at {}",
                path.display()
            );
            if op == Action::Install {
                changed = update(&path, opts.dry_run, |old| {
                    ensure!(old.is_none_or(owned_skill), "existing skill differs");
                    Ok(SKILL.as_bytes().to_vec())
                })?["changed"]
                    == true;
            } else if !opts.dry_run {
                if state == "connected" {
                    fs::remove_file(&path)?;
                }
                if dir.exists() && fs::read_dir(&dir)?.next().is_none() {
                    fs::remove_dir(&dir)?;
                }
                changed = state == "connected";
            } else {
                changed = state == "connected";
            }
            if opts.dry_run {
                state
            } else {
                skill_state(&dir)?
            }
        };
        files.push(json!({"target":label(client),"path":path,"status":state,"detected":detected,"changed":changed,"dry_run":opts.dry_run}));
    }
    Ok(json!({"files":files}))
}

impl McpTarget {
    const CLIENTS: [Self; 8] = [
        Self::Claude,
        Self::Codex,
        Self::Agy,
        Self::Pi,
        Self::Omp,
        Self::Opencode,
        Self::Cursor,
        Self::Other,
    ];
    fn client(self) -> Option<SkillTarget> {
        Some(match self {
            Self::Claude => SkillTarget::Claude,
            Self::Codex => SkillTarget::Codex,
            Self::Agy => SkillTarget::Agy,
            Self::Pi => SkillTarget::Pi,
            Self::Omp => SkillTarget::Omp,
            Self::Opencode => SkillTarget::Opencode,
            Self::Cursor => SkillTarget::Cursor,
            Self::Other => SkillTarget::Other,
            Self::Json => return None,
        })
    }
    fn path(self, h: &Path) -> PathBuf {
        match self {
            Self::Claude => h.join(".claude.json"),
            Self::Codex => codex_home(h).join("config.toml"),
            Self::Cursor => h.join(".cursor/mcp.json"),
            Self::Agy => h.join(".gemini/config/mcp_config.json"),
            Self::Omp => h.join(".omp/agent/mcp.json"),
            Self::Opencode => {
                if let Some(path) = std::env::var_os("OPENCODE_CONFIG") {
                    return PathBuf::from(path);
                }
                let dir = config_home(h).join("opencode");
                let jsonc = dir.join("opencode.jsonc");
                if jsonc.exists() {
                    jsonc
                } else {
                    dir.join("opencode.json")
                }
            }
            Self::Other | Self::Pi | Self::Json => unreachable!(),
        }
    }
}

// A conflicting entry may contain user options. Keep it intact on both install and uninstall.
fn json_edit(
    old: Option<&[u8]>,
    key: &str,
    entry: &Value,
    op: Action,
) -> Result<(&'static str, Vec<u8>)> {
    let original = old.unwrap_or_default();
    let mut doc: Value = match old {
        Some(v) if !v.iter().all(u8::is_ascii_whitespace) => {
            serde_json::from_slice(v).context("invalid JSON configuration")?
        }
        _ => json!({}),
    };
    let obj = doc
        .as_object_mut()
        .context("expected configuration object")?;
    let current = obj
        .get(key)
        .map(|v| v.as_object().context("expected MCP server object"))
        .transpose()?
        .and_then(|s| s.get("furin"));
    let state = match current {
        Some(v) if v == entry => "connected",
        Some(_) => "conflict",
        None => "disconnected",
    };
    if op == Action::Status {
        return Ok((state, vec![]));
    }
    ensure!(
        state != "conflict",
        "existing furin MCP configuration differs"
    );
    if (op == Action::Install) == (state == "connected") {
        return Ok((state, original.to_vec()));
    }
    let servers = obj
        .entry(key)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .unwrap();
    if op == Action::Install {
        servers.insert("furin".into(), entry.clone());
    } else {
        servers.remove("furin");
    }
    let mut bytes = serde_json::to_vec_pretty(&doc)?;
    bytes.push(b'\n');
    Ok((state, bytes))
}

fn toml_edit_config(
    old: Option<&[u8]>,
    command: &str,
    op: Action,
) -> Result<(&'static str, Vec<u8>)> {
    let original = old.unwrap_or_default();
    let mut doc = std::str::from_utf8(original)?
        .parse::<DocumentMut>()
        .context("invalid TOML configuration")?;
    let current = doc
        .get("mcp_servers")
        .map(|i| i.as_table_like().context("expected mcp_servers table"))
        .transpose()?
        .and_then(|t| t.get("furin"));
    let state = match current {
        None => "disconnected",
        Some(i)
            if i.as_table_like().is_some_and(|t| {
                t.len() == 2
                    && t.get("command").and_then(Item::as_str) == Some(command)
                    && t.get("args").and_then(Item::as_array).is_some_and(|a| {
                        a.len() == 1 && a.get(0).and_then(|v| v.as_str()) == Some("mcp")
                    })
            }) =>
        {
            "connected"
        }
        Some(_) => "conflict",
    };
    if op == Action::Status {
        return Ok((state, vec![]));
    }
    ensure!(
        state != "conflict",
        "existing furin MCP configuration differs"
    );
    if (op == Action::Install) == (state == "connected") {
        return Ok((state, original.to_vec()));
    }
    let servers = doc
        .entry("mcp_servers")
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_like_mut()
        .unwrap();
    if op == Action::Install {
        let mut t = Table::new();
        t["command"] = toml_edit::value(command);
        let mut args = Array::new();
        args.push("mcp");
        t["args"] = toml_edit::value(args);
        servers.insert("furin", Item::Table(t));
    } else {
        servers.remove("furin");
    }
    Ok((state, doc.to_string().into_bytes()))
}

pub fn mcp(action: McpAction) -> Result<Value> {
    let (op, opts) = match action {
        McpAction::Install(o) => (Action::Install, o),
        McpAction::Status(o) => (Action::Status, o),
        McpAction::Uninstall(o) => (Action::Uninstall, o),
    };
    let exe = std::env::current_exe()?;
    let command = exe.to_str().context("invalid executable path")?;
    let standard = json!({"command":command,"args":["mcp"]});
    let fallback = McpTarget::Json;
    let targets = match opts.target.as_ref() {
        Some(t) => std::slice::from_ref(t),
        None if op == Action::Status => &McpTarget::CLIENTS[..],
        None => std::slice::from_ref(&fallback),
    };
    let h = home()?;
    let mut files = Vec::new();
    for &client in targets {
        if client == McpTarget::Json && opts.config.is_none() {
            ensure!(op == Action::Install, "select a client or pass --config");
            return Ok(json!({"mcpServers":{"furin":standard}}));
        }
        let detected = client.client().is_some_and(|c| c.detected(&h));
        if matches!(client, McpTarget::Pi | McpTarget::Other) {
            let result = json!({"target":label(client),"path":"","detected":detected,"changed":false,
                "status":"manual","snippet":{"mcpServers":{"furin":standard}}});
            if op != Action::Status {
                return Ok(result);
            }
            files.push(result);
            continue;
        }
        let path = opts.config.clone().unwrap_or_else(|| client.path(&h));
        let (key, entry) = if client == McpTarget::Opencode {
            (
                "mcp",
                json!({"type":"local","command":[command,"mcp"],"enabled":true}),
            )
        } else {
            ("mcpServers", standard.clone())
        };
        let edit = |old: Option<&[u8]>, op| {
            if client == McpTarget::Codex {
                toml_edit_config(old, command, op)
            } else {
                json_edit(old, key, &entry, op)
            }
        };
        let contents = existing(&path);
        let manual = client == McpTarget::Opencode
            && path.extension().is_some_and(|e| e == "jsonc")
            && contents
                .as_ref()
                .ok()
                .and_then(Option::as_deref)
                .is_some_and(|b| {
                    !b.iter().all(u8::is_ascii_whitespace)
                        && serde_json::from_slice::<Value>(b).is_err()
                });
        let mut info =
            json!({"target":label(client),"path":path,"detected":detected,"changed":false});
        if manual {
            info["status"] = json!("manual");
            info["snippet"] = json!({key:{"furin":entry}});
        } else if op == Action::Status {
            info["status"] = json!(contents
                .and_then(|old| edit(old.as_deref(), op))
                .map(|r| r.0)
                .unwrap_or("conflict"));
        } else if op == Action::Uninstall && contents?.is_none() {
            info["status"] = json!("disconnected");
        } else {
            let result = update(&path, opts.dry_run, |old| Ok(edit(old, op)?.1))?;
            info["changed"] = result["changed"].clone();
            info["dry_run"] = json!(opts.dry_run);
        }
        if op != Action::Status {
            return Ok(info);
        }
        files.push(info);
    }
    Ok(json!({"files":files}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_json_configs_install_and_disconnect() {
        let entry = json!({"command":"furin","args":["mcp"]});
        for bytes in [b"".as_slice(), b" \t\r\n", b"{}"] {
            for key in ["mcpServers", "mcp"] {
                assert_eq!(
                    json_edit(Some(bytes), key, &entry, Action::Status)
                        .unwrap()
                        .0,
                    "disconnected"
                );
                let installed = json_edit(Some(bytes), key, &entry, Action::Install)
                    .unwrap()
                    .1;
                assert_eq!(
                    json_edit(Some(&installed), key, &entry, Action::Status)
                        .unwrap()
                        .0,
                    "connected"
                );
                let removed = json_edit(Some(&installed), key, &entry, Action::Uninstall)
                    .unwrap()
                    .1;
                assert_eq!(
                    json_edit(Some(&removed), key, &entry, Action::Status)
                        .unwrap()
                        .0,
                    "disconnected"
                );
            }
        }
        assert!(json_edit(Some(b"{"), "mcpServers", &entry, Action::Status).is_err());
    }
    #[test]
    fn config_conflicts_and_parse_errors_leave_file_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("client.json");
        for original in [
            r#"{"mcpServers":{"furin":{"command":"custom"}}}"#,
            "invalid json",
        ] {
            fs::write(&path, original).unwrap();
            let result = update(&path, false, |old| {
                Ok(json_edit(
                    old,
                    "mcpServers",
                    &json!({"command":"furin","args":["mcp"]}),
                    Action::Install,
                )?
                .1)
            });
            assert!(result.is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), original);
        }
    }

    #[test]
    fn toml_merge_preserves_comments_and_other_servers() {
        let text = "# custom configuration\n[mcp_servers.example]\ncommand = 'example'\n";
        let merged = toml_edit_config(Some(text.as_bytes()), "furin", Action::Install)
            .unwrap()
            .1;
        assert!(std::str::from_utf8(&merged).unwrap().contains(text));
        assert_eq!(
            toml_edit_config(Some(&merged), "furin", Action::Install)
                .unwrap()
                .1,
            merged
        );
        assert!(toml_edit_config(Some(&merged), "different", Action::Install).is_err());
    }

    #[test]
    fn preview_and_conflicting_skill_are_non_destructive() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("skills/furin/SKILL.md");
        assert_eq!(
            owned_file(&path, b"original", true).unwrap()["changed"],
            true
        );
        assert!(!path.parent().unwrap().exists());
        owned_file(&path, b"custom", false).unwrap();
        assert!(owned_file(&path, SKILL.as_bytes(), false).is_err());
        assert_eq!(fs::read(path).unwrap(), b"custom");
    }
}
