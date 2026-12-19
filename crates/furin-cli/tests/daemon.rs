use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::Sha256;
use std::os::unix::fs::PermissionsExt;
use std::{
    cell::Cell,
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tiny_http::{Response, Server};

struct Sandbox {
    dir: TempDir,
    pid: Cell<i32>,
    marker: String,
}
impl Sandbox {
    fn new() -> Self {
        Self::with_tools(&[])
    }
    fn with_tools(tools: &[&str]) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("furin-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .unwrap();
        let s = Self {
            dir,
            pid: Cell::new(0),
            marker: furin_core::id("test"),
        };
        let bin = s.dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        for name in tools {
            let path = bin.join(name);
            fs::write(
                &path,
                r#"#!/bin/sh
name=${0##*/}
printf '%s\n' "$@" > "$FURIN_TEST_OUTPUT_DIR/$name.args"
pwd > "$FURIN_TEST_OUTPUT_DIR/$name.cwd"
"#,
            )
            .unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        s.start();
        s
    }
    fn call(&self, args: &[&str], code: i32) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_furin"))
            .env("FURIN_HOME", self.dir.path())
            .env("FURIN_TEST_OUTPUT_DIR", self.dir.path())
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    self.dir.path().join("bin").display(),
                    std::env::var("PATH").unwrap_or_default()
                ),
            )
            .env("FURIN_TEST_VALUE", &self.marker)
            .current_dir(self.dir.path())
            .env_remove("ORCA_CLI_COMMAND")
            .env_remove("ORCA_ENVIRONMENT")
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
    fn start(&self) {
        let info = self.call(&["doctor"], 0);
        assert_eq!(info["socket_mode"], "600");
        self.pid.set(info["daemon"]["pid"].as_i64().unwrap() as i32);
    }
    fn crash(&self) {
        let p = self.pid.replace(0);
        assert!(p > 1);
        assert_eq!(unsafe { libc::kill(p, libc::SIGKILL) }, 0);
        eventually(|| UnixStream::connect(self.dir.path().join("furin.sock")).is_err());
    }
    fn ready(&self, id: &str) {
        eventually(|| {
            self.call(&["logs", id], 0)["deliveries"]
                .as_array()
                .is_some_and(|d| !d.is_empty() && d.iter().all(|v| v["delivered"] == true))
        })
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        let p = self.pid.get();
        if p > 1 {
            unsafe { libc::kill(p, libc::SIGTERM) };
            for _ in 0..100 {
                if !self.dir.path().join("furin.sock").exists() {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
}
fn eventually(mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(8), "timed out");
        thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn tier_one_cli_and_wait_exit_codes() {
    let s = Sandbox::new();
    assert_eq!(
        s.call(
            &[
                "probe",
                "cmd",
                "--until",
                "exit == 7 && text contains \"ready\"",
                "--",
                "/bin/sh",
                "-c",
                "echo ready; echo diagnostic >&2; exit 7"
            ],
            0
        )["matched"],
        true
    );
    let cmd = s.call(
        &["probe", "cmd", "--", "/bin/sh", "-c", "echo diagnostic >&2"],
        0,
    );
    assert_eq!(cmd["observation"]["value"]["stderr"], "diagnostic\n");
    assert!(s.call(
        &[
            "probe",
            "cmd",
            "--sample-timeout",
            "50ms",
            "--",
            "/bin/sleep",
            "20"
        ],
        3
    )["error"]
        .is_string());
    fs::write(s.dir.path().join("sample"), "ok").unwrap();
    assert_eq!(
        s.call(
            &[
                "probe",
                "fs",
                "sample",
                "--content",
                "--until",
                "text contains \"ok\""
            ],
            0
        )["matched"],
        true
    );
    assert!(
        s.call(&["probe", "fs", ".", "--content"], 0)["observation"]["value"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "sample")
    );
    assert_eq!(
        s.call(&["wait", "fs", "sample", "--timeout", "1s"], 0)["state"],
        "matched"
    );
    assert_eq!(
        s.call(
            &[
                "wait",
                "fs",
                "missing",
                "--every",
                "8s",
                "--timeout",
                "150ms"
            ],
            2
        )["state"],
        "timed_out"
    );
    assert_eq!(
        s.call(&["wait", "cmd", "--", "/nonexistent/furin-test-command"], 3)["state"],
        "failed"
    );
    assert_eq!(
        s.call(&["probe", "proc", &s.pid.get().to_string()], 0)["matched"],
        true
    );
    assert_eq!(s.call(&["probe", "proc", "furin"], 0)["matched"], true);
    assert_eq!(
        s.call(
            &[
                "probe",
                "proc",
                "furin-no-such-process",
                "--until",
                "gone()"
            ],
            0
        )["matched"],
        true
    );
}
#[test]
fn timeout_invokes_shell_and_cancel_is_idempotent() {
    let s = Sandbox::new();
    let job = s.call(
        &[
            "watch",
            "fs",
            "missing",
            "--timeout",
            "200ms",
            "--wake",
            "shell:cat > deadline.json",
        ],
        0,
    );
    let id = job["id"].as_str().unwrap();
    s.ready(id);
    let event: Value =
        serde_json::from_slice(&fs::read(s.dir.path().join("deadline.json")).unwrap()).unwrap();
    assert_eq!(event["kind"], "timed_out");
    assert_eq!(event["schema"], "furin.event/v1");
    assert_eq!(event["untrusted"], true);
    let id = s.call(&["watch", "fs", "absent"], 0)["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(s.call(&["cancel", &id], 0)["cancelled"], 1);
    assert_eq!(s.call(&["cancel", &id], 0)["cancelled"], 0);
    assert_eq!(s.call(&["purge"], 0)["purged"], 2);
}
#[test]
fn restart_replays_webhook_and_recovers_running_watch() {
    let s = Sandbox::new();
    let server = Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.server_addr());
    let permit = Arc::new(AtomicBool::new(false));
    let permit_worker = permit.clone();
    let marker = s.marker.clone();
    let (tx, rx) = mpsc::channel();
    let worker = thread::spawn(move || {
        while let Some(mut req) = server.recv_timeout(Duration::from_secs(8)).unwrap() {
            let mut body = String::new();
            req.as_reader().read_to_string(&mut body).unwrap();
            if req.url() == "/state" {
                assert_eq!(req.method().as_str(), "POST");
                assert_eq!(body, "query");
                assert!(req
                    .headers()
                    .iter()
                    .any(|h| h.field.equiv("Authorization") && h.value.as_str() == marker));
                req.respond(Response::from_string(r#"{"build":{"ready":true}}"#))
                    .unwrap();
            } else {
                let event: Value = serde_json::from_str(&body).unwrap();
                let mut mac = Hmac::<Sha256>::new_from_slice(marker.as_bytes()).unwrap();
                mac.update(body.as_bytes());
                let signature = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
                assert!(req
                    .headers()
                    .iter()
                    .any(|h| h.field.equiv("X-Furin-Signature") && h.value.as_str() == signature));
                assert!(req
                    .headers()
                    .iter()
                    .any(|h| h.field.equiv("Idempotency-Key")
                        && h.value.as_str() == event["event_id"]));
                let ok = permit_worker.load(Ordering::SeqCst);
                req.respond(Response::empty(if ok { 204 } else { 503 }))
                    .unwrap();
                tx.send(event).unwrap();
                if ok {
                    return;
                }
            }
        }
        panic!("mock endpoint timed out");
    });
    let parked = s.call(
        &[
            "watch",
            "fs",
            "flag",
            "--every",
            "80ms",
            "--wake",
            "shell:cat > recovered.json",
        ],
        0,
    );
    let j = s.call(
        &[
            "watch",
            "http",
            &format!("{url}/state"),
            "--method",
            "POST",
            "--body",
            "query",
            "--header-env",
            "Authorization=FURIN_TEST_VALUE",
            "--jsonpath",
            "$.build",
            "--until",
            "json($.ready) == true",
            "--wake",
            &format!("webhook:{url}/event"),
            "--hmac-key-env",
            "FURIN_TEST_VALUE",
            "--wake",
            "shell:cat > matched.json",
        ],
        0,
    );
    let id = j["id"].as_str().unwrap();
    let first = rx.recv_timeout(Duration::from_secs(7)).unwrap();
    eventually(|| {
        s.call(&["logs", id], 0)["deliveries"][0]["attempts"]
            .as_i64()
            .unwrap()
            >= 1
    });
    s.crash();
    permit.store(true, Ordering::SeqCst);
    fs::write(s.dir.path().join("flag"), "ready").unwrap();
    s.start();
    let mut replay = rx.recv_timeout(Duration::from_secs(6)).unwrap();
    worker.join().unwrap();
    for v in rx.try_iter() {
        replay = v;
    }
    assert_eq!(first["event_id"], replay["event_id"]);
    assert_eq!(replay["kind"], "matched");
    s.ready(id);
    s.ready(parked["id"].as_str().unwrap());
    assert!(s.dir.path().join("recovered.json").exists());
    let shell: Value =
        serde_json::from_slice(&fs::read(s.dir.path().join("matched.json")).unwrap()).unwrap();
    assert_eq!(first, shell);
    let db = rusqlite::Connection::open(s.dir.path().join("state.db")).unwrap();
    assert_eq!(
        db.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    for file in ["state.db", "state.db-wal"] {
        if let Ok(bytes) = fs::read(s.dir.path().join(file)) {
            for secret in [s.marker.as_bytes(), b"Authorization", b"FURIN_TEST_VALUE"] {
                assert!(!bytes.windows(secret.len()).any(|v| v == secret));
            }
        }
    }
    assert!(!s.call(&["logs", id], 0).to_string().contains(&s.marker));
}
#[test]
fn json_rpc_errors_keep_the_daemon_available() {
    let s = Sandbox::new();
    for (request, code) in [
        ("bad", -32700),
        (
            r#"{"jsonrpc":"2.0","id":2,"method":"unknown","params":{}}"#,
            -32601,
        ),
    ] {
        let mut socket = UnixStream::connect(s.dir.path().join("furin.sock")).unwrap();
        writeln!(socket, "{request}").unwrap();
        let mut line = String::new();
        BufReader::new(socket).read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["error"]["code"], code);
    }
    assert_eq!(s.call(&["list"], 0), serde_json::json!([]));
}

#[test]
fn agent_and_tmux_adapters_invoke_configured_targets() {
    let tools = ["claude", "codex", "opencode", "pi", "tmux", "orca", "paseo"];
    let s = Sandbox::with_tools(&tools);
    let w = s.call(
        &[
            "watch",
            "fs",
            ".",
            "--wake",
            "claude:session",
            "--wake",
            "orca:session",
            "--wake",
            "paseo:session",
            "--wake",
            "codex:session",
            "--wake",
            "opencode:session",
            "--wake",
            "pi:session",
            "--wake",
            "tmux:%2",
            "--context",
            "continue when ready",
        ],
        0,
    );
    let id = w["id"].as_str().unwrap();
    s.ready(id);
    for (name, prefix) in [
        ("claude", "--resume\nsession\n-p\n"),
        ("codex", "exec\nresume\nsession\n"),
        ("pi", "--session\nsession\n-p\n"),
        ("opencode", "run\n--session\nsession\n"),
    ] {
        let args = fs::read_to_string(s.dir.path().join(format!("{name}.args"))).unwrap();
        assert!(args.starts_with(prefix));
        assert!(args.contains("<<<FURIN_DATA\n"));
        assert!(args.contains("FURIN_DATA>>>"));
        assert!(args.contains("continue when ready"));
        let cwd = fs::read_to_string(s.dir.path().join(format!("{name}.cwd"))).unwrap();
        assert_eq!(
            fs::canonicalize(cwd.trim_end()).unwrap(),
            s.dir.path().canonicalize().unwrap()
        );
    }
    for (tool, prefix) in [
        ("orca", "agent\nsend\nsession\n"),
        ("paseo", "send\nsession\n"),
    ] {
        let args = fs::read_to_string(s.dir.path().join(format!("{tool}.args"))).unwrap();
        assert!(args.starts_with(prefix) && args.contains("<<<FURIN_DATA"));
    }
    let keys = fs::read_to_string(s.dir.path().join("tmux.args")).unwrap();
    assert!(keys.contains(id));
    assert!(keys.contains("<<<FURIN_DATA "));
    assert!(keys.contains("continue when ready"));
    assert!(keys.ends_with("Enter\n"));
}

#[test]
fn command_probe_cannot_modify_file_in_working_directory() {
    let s = Sandbox::new();
    let response = s.call(
        &["probe", "cmd", "--", "/usr/bin/touch", "should-not-exist"],
        0,
    );
    assert_eq!(response["matched"], false);
    assert!(!s.dir.path().join("should-not-exist").exists());
}

#[test]
fn crash_after_receiver_accepts_the_body_replays_the_same_event() {
    let s = Sandbox::new();
    let server = Server::http("127.0.0.1:0").unwrap();
    let target = format!("webhook:http://{}/wake", server.server_addr());
    let job = s.call(&["watch", "fs", ".", "--wake", &target], 0);
    let receive = || {
        let mut request = server
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        let mut body = String::new();
        request.as_reader().read_to_string(&mut body).unwrap();
        let event: Value = serde_json::from_str(&body).unwrap();
        (request, event)
    };
    let (first, a) = receive();
    s.crash();
    drop(first);
    s.start();
    let (second, b) = receive();
    second.respond(Response::empty(204)).unwrap();
    assert_eq!(a, b);
    assert!(a["result"].as_str().unwrap().starts_with("<<<FURIN_DATA\n"));
    s.ready(job["id"].as_str().unwrap());
}

#[test]
fn visual_watch_suspends_rebinds_and_confirms_after_resume() {
    use serde_json::json;
    use std::{os::unix::net::UnixListener, sync::atomic::AtomicUsize};
    let s = Sandbox::new();
    let socket = UnixListener::bind(s.dir.path().join("sense.sock")).unwrap();
    socket.set_nonblocking(true).unwrap();
    let blocked = Arc::new(AtomicBool::new(false));
    let misses = Arc::new(AtomicUsize::new(0));
    let captures = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let fixture = {
        let (stop, blocked, misses, captures) = (
            stop.clone(),
            blocked.clone(),
            misses.clone(),
            captures.clone(),
        );
        thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let Ok((mut stream, _)) = socket.accept() else {
                    thread::sleep(Duration::from_millis(2));
                    continue;
                };
                // Darwin can propagate O_NONBLOCK from the listener to the accepted stream.
                stream.set_nonblocking(false).unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                let v: Value = serde_json::from_str(&line).unwrap();
                let result = match v["method"].as_str().unwrap() {
                    "status" => {
                        json!({"screen_recording":!blocked.load(Ordering::SeqCst),"screen_locked":false,"ocr_ready":true})
                    }
                    "windows" => {
                        json!({"windows":[{"window_id":17,"title":"Build","bundle_id":"example.fixture","onscreen":true}]})
                    }
                    "locate" => {
                        if v["params"]["text"] == "absent" {
                            misses.fetch_add(1, Ordering::SeqCst);
                            json!({"matches":[]})
                        } else {
                            json!({"matches":[{"x":0.1,"y":0.2,"width":0.2,"height":0.1}]})
                        }
                    }
                    "capture" => {
                        assert_eq!(v["params"]["window_id"], 17);
                        assert_eq!(v["params"]["region"]["width"], 0.2);
                        let n = captures.fetch_add(1, Ordering::SeqCst);
                        if n == 0 {
                            blocked.store(true, Ordering::SeqCst);
                        }
                        json!({"lines":[{"text":"Success"}],"dhash":if n%2==0{"0000000000000000"}else{"0000000000000001"}})
                    }
                    _ => unreachable!(),
                };
                writeln!(
                    stream,
                    "{}",
                    json!({"jsonrpc":"2.0","id":v["id"],"result":result})
                )
                .unwrap();
            }
        })
    };
    let args = [
        "watch",
        "visual",
        "--window",
        "15",
        "--bundle-id",
        "example.fixture",
        "--title-regex",
        "^Build$",
        "--anchor",
        "Build",
        "--every",
        "50ms",
        "--until",
        "text contains \"Success\"",
        "--timeout",
        "5s",
    ];
    let j = s.call(&args, 0);
    let id = j["id"].as_str().unwrap();
    eventually(|| s.call(&["get", id], 0)["state"] == "suspended");
    assert_eq!(
        s.call(&["get", id], 0)["blocked_reason"],
        "permission_denied"
    );
    blocked.store(false, Ordering::SeqCst);
    eventually(|| s.call(&["get", id], 0)["state"] == "matched");
    assert_eq!(captures.load(Ordering::SeqCst), 3);
    let j = s.call(
        &[
            "watch",
            "visual",
            "--window",
            "17",
            "--anchor",
            "absent",
            "--every",
            "50ms",
            "--timeout",
            "4s",
        ],
        0,
    );
    let id = j["id"].as_str().unwrap();
    eventually(|| s.call(&["get", id], 0)["state"] == "failed");
    assert_eq!(misses.load(Ordering::SeqCst), 3);
    blocked.store(true, Ordering::SeqCst);
    assert_eq!(
        s.call(
            &["wait", "visual", "--window", "17", "--timeout", "200ms"],
            2
        )["state"],
        "timed_out"
    );
    stop.store(true, Ordering::SeqCst);
    fixture.join().unwrap();
}

#[test]
fn installed_host_routes_cli_browser_reads_through_native_stdio() {
    use serde_json::json;
    use std::io::Read;
    use std::process::Stdio;
    let s = Sandbox::new();
    let extension_id = "abcdefghijklmnopabcdefghijklmnop";
    let cmd = Command::new(env!("CARGO_BIN_EXE_furin"))
        .args([
            "extension",
            "install",
            "--extension-id",
            extension_id,
            "--json",
        ])
        .env("HOME", s.dir.path())
        .env("FURIN_HOME", s.dir.path())
        .output()
        .unwrap();
    assert!(cmd.status.success());
    let installed: Value = serde_json::from_slice(&cmd.stdout).unwrap();
    let manifest: Value =
        serde_json::from_slice(&fs::read(installed["manifest"].as_str().unwrap()).unwrap())
            .unwrap();
    let origin = format!("chrome-extension://{extension_id}/");
    assert_eq!(manifest["allowed_origins"], json!([origin]));
    let mut host = Command::new(manifest["path"].as_str().unwrap())
        .arg(origin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = host.stdout.take().unwrap();
    let mut input = host.stdin.take().unwrap();
    let extension = thread::spawn(move || {
        for op in ["list_tabs", "selector"] {
            let mut size = [0; 4];
            output.read_exact(&mut size).unwrap();
            let mut data = vec![0; u32::from_ne_bytes(size) as usize];
            output.read_exact(&mut data).unwrap();
            let v: Value = serde_json::from_slice(&data).unwrap();
            assert_eq!(v["params"]["read"]["op"], op);
            let result = if op == "list_tabs" {
                json!({"tabs":[{"id":"7","url":"https://example.org/status","title":"Fixture"}]})
            } else {
                assert_eq!(v["params"]["target_id"], "7");
                json!({"exists":true,"text":"Complete"})
            };
            let bytes =
                serde_json::to_vec(&json!({"jsonrpc":"2.0","id":v["id"],"result":result})).unwrap();
            input
                .write_all(&(bytes.len() as u32).to_ne_bytes())
                .unwrap();
            input.write_all(&bytes).unwrap();
            input.flush().unwrap();
        }
    });
    eventually(|| s.dir.path().join("browser.sock").exists());
    let r = s.call(
        &[
            "probe",
            "browser",
            "--target-id",
            "7",
            "--selector",
            "#status",
            "--until",
            "text contains \"Complete\"",
        ],
        0,
    );
    assert_eq!(r["matched"], true);
    extension.join().unwrap();
    assert!(host.wait().unwrap().success());
}

#[test]
fn passive_status_and_user_cli_link() {
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join("state");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_furin"))
            .env("HOME", home.path())
            .env("FURIN_HOME", &state)
            .args(args)
            .output()
            .unwrap()
    };
    let result = run(&["status", "--json"]);
    assert!(result.status.success());
    let snapshot: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert!(snapshot["daemon"].is_null() && snapshot["sense"].is_null());
    assert!(!state.exists());
    let link = home.path().join(".local/bin/furin");
    for _ in 0..2 {
        assert!(run(&["cli", "install"]).status.success());
        assert_eq!(
            fs::canonicalize(&link).unwrap(),
            fs::canonicalize(env!("CARGO_BIN_EXE_furin")).unwrap()
        );
    }
    fs::remove_file(&link).unwrap();
    fs::write(&link, b"existing command").unwrap();
    assert!(!run(&["cli", "install"]).status.success());
    assert_eq!(fs::read(link).unwrap(), b"existing command");
}

#[test]
fn wake_process_keeps_tool_paths_with_minimal_daemon_environment() {
    // Start a clean daemon explicitly, so the parent session cannot supply its PATH.
    let sandbox = tempfile::tempdir_in("/tmp").unwrap();
    let home = sandbox.path();
    let state = home.join("state");
    let receipt = home.join("paths");
    let cli = |args: &[&str]| {
        let result = Command::new(env!("CARGO_BIN_EXE_furin"))
            .env("HOME", home)
            .env("FURIN_HOME", &state)
            .env("PATH", "/usr/bin:/bin")
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{:?}", result.stdout);
        serde_json::from_slice::<Value>(&result.stdout).unwrap()
    };
    let pid = cli(&["doctor", "--json"])["daemon"]["pid"]
        .as_i64()
        .unwrap() as i32;
    struct Guard(i32);
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe { libc::kill(self.0, libc::SIGTERM) };
        }
    }
    let _guard = Guard(pid);
    let target = format!("shell:printf '%s' \"$PATH\" > '{}'", receipt.display());
    cli(&[
        "watch",
        "fs",
        home.to_str().unwrap(),
        "--wake",
        &target,
        "--json",
    ]);
    eventually(|| {
        fs::read_to_string(&receipt).is_ok_and(|s| {
            s.contains("/opt/homebrew/bin") && s.contains(home.join(".local/bin").to_str().unwrap())
        })
    });
}
