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
    Install {
        #[arg(long, value_enum, default_value = "agents")]
        target: SkillTarget,
        /// Skills directory. Overrides the target's standard skills root.
        #[arg(long)]
        dir: Option<PathBuf>,
        #[arg(long)]
        dry_run: bool,
    },
}
#[derive(Clone, Copy, ValueEnum)]
pub enum SkillTarget {
    Claude,
    Codex,
    Agents,
    All,
}
#[derive(Subcommand)]
pub enum McpAction {
    Install {
        #[arg(long, value_enum, default_value = "json")]
        target: McpTarget,
        /// Override the client's configuration path.
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long)]
        dry_run: bool,
    },
}
#[derive(Clone, Copy, ValueEnum, PartialEq)]
pub enum McpTarget {
    Claude,
    Codex,
    Cursor,
    Json,
}

fn home() -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os("HOME").context("missing HOME")?,
    ))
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
    use std::os::fd::AsRawFd;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let _guard = if dry {
        None
    } else {
        fs::create_dir_all(parent)?;
        let guard = fs::File::open(parent)?;
        ensure!(
            unsafe { libc::flock(guard.as_raw_fd(), libc::LOCK_EX) } == 0,
            "cannot lock installation directory"
        );
        Some(guard)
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

pub fn skill(
    SkillAction::Install {
        target,
        dir,
        dry_run,
    }: SkillAction,
) -> Result<Value> {
    let roots = if let Some(path) = dir {
        vec![path]
    } else {
        let home = home()?;
        let claude = home.join(".claude/skills");
        let codex = codex_home(&home).join("skills");
        let agents = home.join(".agents/skills");
        match target {
            SkillTarget::Claude => vec![claude],
            SkillTarget::Codex => vec![codex],
            SkillTarget::Agents => vec![agents],
            SkillTarget::All => vec![claude, codex, agents],
        }
    };
    let paths = roots
        .iter()
        .map(|s| s.join("furin/SKILL.md"))
        .collect::<Vec<_>>();
    // Detect conflicts across all requested targets before changing any.
    for p in &paths {
        owned_file(p, SKILL.as_bytes(), true)?;
    }
    let files = paths
        .iter()
        .map(|p| owned_file(p, SKILL.as_bytes(), dry_run))
        .collect::<Result<Vec<_>>>()?;
    Ok(json!({"files":files}))
}

fn merge_json(old: Option<&[u8]>, entry: &Value) -> Result<Vec<u8>> {
    let mut doc = match old {
        Some(v) => serde_json::from_slice(v).context("invalid JSON configuration")?,
        None => json!({}),
    };
    let servers = doc
        .as_object_mut()
        .context("expected configuration object")?
        .entry("mcpServers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .context("expected mcpServers object")?;
    if let Some(current) = servers.get("furin") {
        ensure!(current == entry, "existing furin MCP configuration differs");
        return Ok(old.unwrap().to_vec());
    }
    servers.insert("furin".into(), entry.clone());
    let mut bytes = serde_json::to_vec_pretty(&doc)?;
    bytes.push(b'\n');
    Ok(bytes)
}
fn merge_toml(old: Option<&[u8]>, command: &str) -> Result<Vec<u8>> {
    let text = std::str::from_utf8(old.unwrap_or_default())?;
    let mut doc = text
        .parse::<DocumentMut>()
        .context("invalid TOML configuration")?;
    let servers = doc
        .entry("mcp_servers")
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_like_mut()
        .context("expected mcp_servers table")?;
    if let Some(current) = servers.get("furin") {
        let t = current
            .as_table_like()
            .context("expected furin MCP table")?;
        ensure!(
            t.get("command").and_then(Item::as_str) == Some(command)
                && t.get("args").and_then(Item::as_array).is_some_and(
                    |a| a.len() == 1 && a.get(0).and_then(|v| v.as_str()) == Some("mcp")
                ),
            "existing furin MCP configuration differs"
        );
        return Ok(text.as_bytes().to_vec());
    }
    let mut t = Table::new();
    t["command"] = toml_edit::value(command);
    let mut args = Array::new();
    args.push("mcp");
    t["args"] = toml_edit::value(args);
    servers.insert("furin", Item::Table(t));
    Ok(doc.to_string().into_bytes())
}

pub fn mcp(
    McpAction::Install {
        target,
        config,
        dry_run,
    }: McpAction,
) -> Result<Value> {
    let exe = std::env::current_exe()?;
    let command = exe.to_str().context("invalid executable path")?;
    let entry = json!({"command":command,"args":["mcp"]});
    if target == McpTarget::Json && config.is_none() {
        return Ok(json!({"mcpServers":{"furin":entry}}));
    }
    let path = match config {
        Some(p) => p,
        None => {
            let h = home()?;
            match target {
                McpTarget::Claude => h.join(".claude.json"),
                McpTarget::Cursor => h.join(".cursor/mcp.json"),
                McpTarget::Codex => codex_home(&h).join("config.toml"),
                McpTarget::Json => bail!("missing config path"),
            }
        }
    };
    update(&path, dry_run, |old| {
        if target == McpTarget::Codex {
            merge_toml(old, command)
        } else {
            merge_json(old, &entry)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
                merge_json(old, &json!({"command":"furin","args":["mcp"]}))
            });
            assert!(result.is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), original);
        }
    }

    #[test]
    fn toml_merge_preserves_comments_and_other_servers() {
        let text = "# custom configuration\n[mcp_servers.example]\ncommand = 'example'\n";
        let merged = merge_toml(Some(text.as_bytes()), "furin").unwrap();
        assert!(std::str::from_utf8(&merged).unwrap().contains(text));
        assert_eq!(merge_toml(Some(&merged), "furin").unwrap(), merged);
        assert!(merge_toml(Some(&merged), "different").is_err());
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
