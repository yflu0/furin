//! Public CLI cleanup tests never address the login user's launchd domain or preferences.
use serde_json::{json, Value};
use std::{fs, os::unix::fs::symlink, path::Path, process::Command};

fn call(home: &Path, args: &[&str], code: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_furin"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn write(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}
#[test]
fn full_preview_cleanup_and_second_run() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let h = dir.path();
    let run = |args: &[&str]| call(h, args, 0);
    let files = run(&["skill", "install", "--target", "all"])["files"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(files.len(), 8);
    for file in &files {
        let path = Path::new(file["path"].as_str().unwrap());
        write(&path.parent().unwrap().join("notes"), b"keep");
        write(
            &path
                .parent()
                .unwrap()
                .with_file_name("other")
                .join("SKILL.md"),
            b"keep",
        );
    }
    let clients = run(&["mcp", "status"])["files"].as_array().unwrap().clone();
    for client in &clients {
        let path = Path::new(client["path"].as_str().unwrap());
        if path.as_os_str().is_empty() {
            continue;
        }
        let doc = if client["target"] == "codex" {
            "# personal settings\nsetting = 1\n[mcp_servers.other]\ncommand = 'custom'\n".into()
        } else {
            let key = if client["target"] == "opencode" {
                "mcp"
            } else {
                "mcpServers"
            };
            json!({"setting":1,key:{"other":{"command":"custom"}}}).to_string()
        };
        write(path, doc.as_bytes());
        run(&[
            "mcp",
            "install",
            "--target",
            client["target"].as_str().unwrap(),
        ]);
    }
    for name in ["sh.furin.daemon", "sh.furin.sense"] {
        write(&h.join(format!("Library/LaunchAgents/{name}.plist")), format!(r#"<plist version="1.0"><dict><key>Label</key><string>{name}</string></dict></plist>"#).as_bytes());
    }
    let prefs = h.join("Library/Preferences/sh.furin.app.plist");
    write(&prefs, b"temporary preferences");
    write(&h.join("tmp/sh.furin.settings.lock"), b"");
    write(&h.join("Library/Caches/sh.furin.app/cache"), b"cache");
    let sense_cache = h.join("Library/Caches/FurinSense");
    let cached_model = sense_cache.join("com.apple.e5rt.e5bundlecache/model");
    write(&cached_model, b"cache");
    let extra = h.join("Library/Caches/sh.furin.unrelated/cache");
    write(&extra, b"keep");
    run(&["cli", "install"]);
    let host = run(&[
        "extension",
        "install",
        "--extension-id",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    ])["manifest"]
        .as_str()
        .unwrap()
        .to_owned();
    let brave = h.join("Library/Application Support/BraveSoftware/Brave-Browser/NativeMessagingHosts/sh.furin.bridge.json");
    write(&brave, &fs::read(&host).unwrap());
    let unrelated_manifest = brave.with_file_name("other.json");
    write(&unrelated_manifest, b"keep");
    let data = h.join(".furin");
    write(&data.join("state.db"), b"fixture");
    drop(std::os::unix::net::UnixListener::bind(data.join("furin.sock")).unwrap());
    assert!(data.join("furin.sock").exists());
    let plan = run(&["cleanup", "--dry-run"]);
    assert_eq!(run(&["cleanup"]), plan);
    assert_eq!(plan["dry_run"], true);
    assert!(plan["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["path"] == json!(sense_cache) && item["status"] == "planned"));
    assert!(cached_model.is_file());
    assert!(prefs.exists() && data.exists() && Path::new(&host).exists());
    assert!(files
        .iter()
        .all(|f| Path::new(f["path"].as_str().unwrap()).is_file()));
    let result = run(&["cleanup", "--yes"]);
    assert_eq!(result["dry_run"], false);
    assert!(!sense_cache.exists());
    for (preview, item) in plan["items"]
        .as_array()
        .unwrap()
        .iter()
        .zip(result["items"].as_array().unwrap())
    {
        assert_eq!(item["path"], preview["path"]);
        assert_eq!(
            item["status"],
            if preview["status"] == "planned" {
                "removed"
            } else {
                "absent"
            }
        );
    }
    assert!(!prefs.exists() && !data.exists() && !Path::new(&host).exists());
    assert!(fs::symlink_metadata(h.join(".local/bin/furin")).is_err());
    assert_eq!(fs::read(extra).unwrap(), b"keep");
    assert!(!brave.exists());
    assert_eq!(fs::read(unrelated_manifest).unwrap(), b"keep");
    for file in files {
        let path = Path::new(file["path"].as_str().unwrap());
        assert!(!path.exists());
        assert_eq!(fs::read(path.with_file_name("notes")).unwrap(), b"keep");
        assert!(path
            .parent()
            .unwrap()
            .with_file_name("other")
            .join("SKILL.md")
            .is_file());
    }
    for client in clients {
        let path = Path::new(client["path"].as_str().unwrap());
        if path.as_os_str().is_empty() {
            continue;
        }
        let text = fs::read_to_string(path).unwrap();
        assert!(!text.contains("furin"));
        assert!(text.contains("setting") && text.contains("other") && text.contains("custom"));
    }
    assert!(run(&["cleanup", "--yes"])["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|i| i["status"] == "absent"));
}

#[test]
fn preserves_unverified_files_and_reports_each_error() {
    let dir = tempfile::tempdir().unwrap();
    let h = dir.path();
    let outside = tempfile::tempdir().unwrap();
    let protected = outside.path().join("config.toml");
    write(&protected, b"[mcp_servers.furin]\ncommand='keep'");
    symlink(outside.path(), h.join(".codex")).unwrap();
    let paths = [
        ".local/bin/furin",
        ".claude.json",
        ".pi/agent/skills/furin/SKILL.md",
    ];
    for path in paths {
        write(&h.join(path), b"custom");
    }
    write(&h.join(".furin/notes"), b"remove");
    let result = call(h, &["cleanup", "--yes"], 3);
    assert!(result["failed"].as_u64().unwrap() >= 4);
    assert!(result["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["status"] == "failed")
        .all(|i| i["reason"].is_string()));
    assert!(!h.join(".furin").exists());
    for path in paths {
        assert_eq!(fs::read(h.join(path)).unwrap(), b"custom");
    }
    assert_eq!(
        fs::read(protected).unwrap(),
        b"[mcp_servers.furin]\ncommand='keep'"
    );
}

#[test]
fn preserves_jsonc_comments_and_exact_unrelated_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".config/opencode/opencode.jsonc");
    let before = "{/*shared*/\"mcp\":{\"other\":123456789012345678901234567890,/*retain*/\"furin\":{\"command\":[\"old\",\"mcp\"]}/*also retain*/},\"custom\":true,}";
    write(&path, before.as_bytes());
    call(dir.path(), &["cleanup", "--yes"], 0);
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        before.replace(
            ",/*retain*/\"furin\":{\"command\":[\"old\",\"mcp\"]}",
            "/*retain*/"
        )
    );
}

#[test]
fn custom_state_recorded_by_launchd_preserves_neighbor_files() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let h = dir.path();
    let state = h.join("configured");
    fs::create_dir(&state).unwrap();
    write(&state.join("specs.key"), &[0; 32]);
    write(&state.join("state.db"), b"SQLite format 3\0");
    write(&state.join("specs/w_01H00000000000000000000000"), b"owned");
    write(&state.join("specs/notes"), b"keep");
    write(&state.join("keep.txt"), b"keep");
    write(&h.join("Library/LaunchAgents/sh.furin.daemon.plist"),format!(r#"<plist version="1.0"><dict><key>Label</key><string>sh.furin.daemon</string><key>EnvironmentVariables</key><dict><key>FURIN_HOME</key><string>{}</string></dict></dict></plist>"#,state.display()).as_bytes());
    call(h, &["cleanup", "--dry-run"], 0);
    assert!(state.join("state.db").is_file());
    call(h, &["cleanup", "--yes"], 0);
    assert!(!state.join("state.db").exists() && !state.join("specs.key").exists());
    assert!(state.join("specs/notes").exists() && state.join("keep.txt").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn live_unrecognized_listener_keeps_its_state_directory() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let state = dir.path().join(".furin");
    fs::create_dir(&state).unwrap();
    let socket = state.join("furin.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let result = call(dir.path(), &["cleanup", "--yes"], 3);
    assert!(result["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["status"] == "failed"
            && item["reason"] == "unrecognized process using furin.sock"));
    assert!(socket.exists());
}
