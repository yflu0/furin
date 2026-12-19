//! Per-client ownership and round trips through the public CLI.
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn call(home: &Path, args: &[&str]) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_furin"))
        .env("HOME", home)
        .env("CODEX_HOME", home.join(".codex"))
        .env("PI_CODING_AGENT_DIR", home.join(".pi/agent"))
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env_remove("OPENCODE_CONFIG")
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out.stdout);
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn every_skill_connects_and_disconnects_independently() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    assert_eq!(
        call(root, &["skill", "status"])["files"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    for target in [
        "claude",
        "codex",
        "agy",
        "pi",
        "omp",
        "opencode",
        "grok-build",
        "agents",
    ] {
        let dir = root.join(target);
        let other = dir.join("other/SKILL.md");
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        fs::write(&other, "keep").unwrap();
        let run = |op| {
            call(
                root,
                &[
                    "skill",
                    op,
                    "--target",
                    target,
                    "--dir",
                    dir.to_str().unwrap(),
                ],
            )["files"][0]
                .clone()
        };
        assert_eq!(run("status")["status"], "disconnected");
        assert_eq!(run("install")["changed"], true);
        assert_eq!(run("install")["changed"], false);
        assert_eq!(run("status")["status"], "connected");
        let sibling = dir.join("furin/notes");
        fs::write(&sibling, "keep").unwrap();
        assert_eq!(run("uninstall")["changed"], true);
        assert_eq!(run("uninstall")["changed"], false);
        assert_eq!(run("status")["status"], "disconnected");
        assert_eq!(fs::read(&other).unwrap(), b"keep");
        assert_eq!(fs::read(&sibling).unwrap(), b"keep");
        fs::remove_file(sibling).unwrap();
        run("install");
        run("uninstall");
        assert!(!dir.join("furin").exists());
    }
}

#[test]
fn every_mcp_client_preserves_unrelated_configuration() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    assert_eq!(
        call(root, &["mcp", "status"])["files"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    for target in ["claude", "codex", "agy", "omp", "opencode", "grok-build"] {
        let path = root.join(target);
        let key = if target == "opencode" {
            "mcp"
        } else {
            "mcpServers"
        };
        let json_doc = json!({"setting":false,key:{"other":{"command":"custom"}}});
        let toml_doc =
            "# retain comment\nsetting = false\n[mcp_servers.other]\ncommand = 'custom'\n";
        let initial = if target == "codex" {
            toml_doc.to_string()
        } else {
            json_doc.to_string()
        };
        fs::write(&path, initial).unwrap();
        let run = |op| {
            call(
                root,
                &[
                    "mcp",
                    op,
                    "--target",
                    target,
                    "--config",
                    path.to_str().unwrap(),
                ],
            )
        };
        assert_eq!(run("status")["files"][0]["status"], "disconnected");
        assert_eq!(run("install")["changed"], true);
        assert_eq!(run("install")["changed"], false);
        assert_eq!(run("status")["files"][0]["status"], "connected");
        assert_eq!(run("uninstall")["changed"], true);
        assert_eq!(run("uninstall")["changed"], false);
        assert_eq!(run("status")["files"][0]["status"], "disconnected");
        let contents = fs::read_to_string(path).unwrap();
        if target == "codex" {
            assert!(contents.contains(toml_doc));
        } else {
            assert_eq!(serde_json::from_str::<Value>(&contents).unwrap(), json_doc);
        }
    }
}

#[test]
fn commented_opencode_config_is_manual_and_byte_preserved() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("opencode.jsonc");
    let original = "{\n// keep comments\n}";
    fs::write(&path, original).unwrap();
    for action in ["install", "uninstall"] {
        let result = call(
            tmp.path(),
            &[
                "mcp",
                action,
                "--target",
                "opencode",
                "--config",
                path.to_str().unwrap(),
            ],
        );
        assert_eq!(result["status"], "manual");
        assert_eq!(result["snippet"]["mcp"]["furin"]["command"][1], "mcp");
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }
}

#[test]
fn default_paths_and_manual_clients_match_the_integration_list() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let skills = call(root, &["skill", "status"]);
    let servers = call(root, &["mcp", "status"]);
    let clients = [
        ("claude", ".claude", Some(".claude.json")),
        ("codex", ".codex", Some(".codex/config.toml")),
        (
            "agy",
            ".gemini/config",
            Some(".gemini/config/mcp_config.json"),
        ),
        ("pi", ".pi/agent", None),
        ("omp", ".omp/agent", Some(".omp/agent/mcp.json")),
        (
            "opencode",
            ".config/opencode",
            Some(".config/opencode/opencode.json"),
        ),
        ("cursor", ".cursor", Some(".cursor/mcp.json")),
        ("other", ".agents", None),
    ];
    for (index, (name, dir, config)) in clients.into_iter().enumerate() {
        assert_eq!(skills["files"][index]["target"], name);
        assert_eq!(servers["files"][index]["target"], name);
        assert_eq!(
            skills["files"][index]["path"],
            json!(root.join(dir).join("skills/furin/SKILL.md"))
        );
        if let Some(path) = config {
            assert_eq!(servers["files"][index]["path"], json!(root.join(path)));
        } else {
            assert_eq!(servers["files"][index]["status"], "manual");
            let snippet = call(root, &["mcp", "install", "--target", name]);
            assert_eq!(
                snippet["snippet"],
                call(root, &["mcp", "install", "--target", "json"])
            );
            assert_eq!(
                call(root, &["mcp", "uninstall", "--target", name])["changed"],
                false
            );
        }
    }
    assert!(fs::read_dir(root).unwrap().next().is_none());
}
