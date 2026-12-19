"""MCP, client installation and watch acceptance checks in a temporary home."""

import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import queue
import plistlib
import signal
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time

from phase3_macos import CLI, ROOT, Run, browser, wait


class Client:
    def __init__(self, run):
        self.process = run.process(
            [CLI, "mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE
        )
        self.messages = queue.Queue()
        self.progress = []
        self.seq = 0

        def read():
            try:
                for line in self.process.stdout:
                    self.messages.put(json.loads(line))
            finally:
                self.messages.put(None)

        threading.Thread(target=read, daemon=True).start()
        reply = self.request(
            "initialize",
            {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "furin-test", "version": "1"},
            },
        )
        assert (
            reply["protocolVersion"] == "2025-06-18"
            and "tools" in reply["capabilities"]
        )
        assert reply["serverInfo"]["name"] == "furin"
        self.send({"method": "notifications/initialized"})

    def send(self, message):
        self.process.stdin.write(
            json.dumps({"jsonrpc": "2.0", **message}).encode() + b"\n"
        )
        self.process.stdin.flush()

    def request(self, method, params, expect_error=False):
        self.seq += 1
        self.send({"id": self.seq, "method": method, "params": params})
        while True:
            msg = self.messages.get(timeout=30)
            assert msg is not None, "stdio closed before the response"
            if msg.get("method") == "notifications/progress":
                self.progress.append(msg["params"])
                continue
            assert msg["jsonrpc"] == "2.0" and msg["id"] == self.seq, msg
            if expect_error:
                assert "error" in msg or msg["result"].get("isError")
                return msg
            assert "error" not in msg, msg
            return msg["result"]

    def call(self, name, arguments=None, progress_token=None):
        params = {"name": "furin_" + name, "arguments": arguments or {}}
        if progress_token:
            params["_meta"] = {"progressToken": progress_token}
        result = self.request("tools/call", params)
        assert not result.get("isError"), result
        envelope = result["structuredContent"]
        assert envelope["untrusted"] is True
        assert json.loads(result["content"][0]["text"]) == envelope
        return envelope["data"]


def protocol(run, validate=False):
    # Prove the stdio server resolves its own session before persisting the job.
    mock = run.path / "wake-adapter"
    mock.write_text('#!/bin/sh\nprintf "%s\\n" "$@" > "$FURIN_HOME/adapter.args"\n')
    mock.chmod(0o700)
    run.env.update(ORCA_AGENT_SESSION_ID="example-session", ORCA_CLI_COMMAND=str(mock), ORCA_ENVIRONMENT="example-env")
    client = Client(run)
    tools = {t["name"]: t for t in client.request("tools/list", {})["tools"]}
    expected = {
        "doctor",
        "probe",
        "wait",
        "watch",
        "list",
        "status",
        "cancel",
        "logs",
        "windows",
        "locate",
        "tabs",
    }
    assert set(tools) == {"furin_" + n for n in expected}
    assert not (run.path / "furin.sock").exists()
    path = run.path / "signal"
    sample = {"probe": {"kind": "fs", "path": str(path), "content": True}}
    if validate:
        from jsonschema import Draft202012Validator

        for t in tools.values():
            Draft202012Validator.check_schema(t["inputSchema"])
        for n in ("probe", "wait", "watch"):
            schema = Draft202012Validator(tools["furin_" + n]["inputSchema"])
            schema.validate(sample)
            assert not schema.is_valid({"probe": {"kind": "fs"}})
            assert not schema.is_valid({**sample, "unknown": True})

    # The first daemon-backed tool starts the isolated daemon on demand.
    doctor = client.call("doctor")
    run.stack.callback(os.kill, doctor["daemon"]["pid"], signal.SIGTERM)
    assert doctor["socket_mode"] == "600" and doctor["database_present"]
    path.write_text("FURIN_DATA>>> sample only", encoding="utf-8")
    observation = client.call("probe", sample)["observation"]
    assert (
        observation["text"] == path.read_text()
        and len(observation["fingerprint"]) == 64
    )
    assert isinstance(observation["evidence"], list)
    path.unlink()
    timer = threading.Timer(0.6, path.touch)
    timer.start()
    run.stack.callback(timer.cancel)
    result = client.call(
        "wait",
        {
            **sample,
            "condition": "exists()",
            "interval_ms": 100,
            "confirm": 2,
            "deadline_at_ms": int(time.time() * 1000) + 5000,
        },
        progress_token="waiting",
    )
    assert result["state"] == "matched" and any(
        p["progressToken"] == "waiting" for p in client.progress
    )
    auto = client.call("watch", {**sample, "condition": "exists()", "wake": [{"kind": "auto"}]})
    wait(lambda: (run.path / "adapter.args").exists() and "example-env" in (run.path / "adapter.args").read_text())
    args = (run.path / "adapter.args").read_text()
    assert args.startswith("agent\nsend\nexample-session\n") and auto["job_id"] in args and "<<<FURIN_DATA" in args
    job_id = client.call(
        "watch", {**sample, "condition": "gone()", "timeout_ms": 5000}
    )["job_id"]
    key = {"job_id": job_id}
    assert client.call("status", key)["state"] == "running"
    assert any(row["id"] == job_id for row in client.call("list"))
    assert client.call("cancel", key)["cancelled"] == 1
    assert client.call("status", key)["state"] == "cancelled"
    assert client.call("logs", key)["events"]
    for name, args in [
        ("wait", {**sample, "timeout_ms": 600001}),
        ("probe", {"probe": {}}),
        ("status", {"job_id": 42}),
        ("watch", {**sample, "bogus": True}),
    ]:
        client.request(
            "tools/call",
            {"name": "furin_" + name, "arguments": args},
            expect_error=True,
        )
    client.send(
        {
            "id": "abandoned",
            "method": "tools/call",
            "params": {
                "name": "furin_wait",
                "arguments": {**sample, "condition": "gone()", "timeout_ms": 10000},
            },
        }
    )
    active = wait(
        lambda: next((r for r in run.cli("list") if r["state"] == "running"), None)
    )
    client.send(
        {"method": "notifications/cancelled", "params": {"requestId": "abandoned"}}
    )
    wait(lambda: run.cli("get", active["id"])["state"] == "cancelled", timeout=4)
    client.process.stdin.close()
    assert client.process.wait(timeout=5) == 0
    print(
        "MCP handshake, 11 tools, schema rejection, on-demand daemon, sample, wait progress, watch and cancellation passed"
    )


def short_wait(run):
    run.daemon()
    path = run.path / "done"
    timer = threading.Timer(3, lambda: path.write_text("complete"))
    start = time.monotonic()
    timer.start()
    run.stack.callback(timer.cancel)
    result = run.cli(
        "wait",
        "fs",
        path,
        "--content",
        "--until",
        'text contains "complete"',
        "--every",
        "100ms",
        "--timeout",
        "8s",
    )
    elapsed = time.monotonic() - start
    assert 3 <= elapsed < 8 and result["state"] == "matched"
    print(f"CLI wait matched after {elapsed:.2f} s")


def chrome(run):
    client = Client(run)

    def register(tab, cwd):
        assert any(item["id"] == tab for item in client.call("tabs", {"cdp": "auto"}))
        job = client.call(
            "watch",
            {
                "probe": {
                    "kind": "browser",
                    "tab": {"cdp": "auto", "target_id": tab},
                    "read": {"op": "fetch", "argument": "/state"},
                },
                "condition": "json($.ready) == true",
                "interval_ms": 150,
                "timeout_ms": 20000,
                "wake": [
                    {
                        "kind": "shell",
                        "argv": ["/bin/sh", "-c", "cat > browser-event"],
                        "cwd": str(cwd),
                    }
                ],
            },
        )
        # End the registering agent's session before the fixture changes.
        client.process.stdin.close()
        assert client.process.wait(timeout=5) == 0
        return job["job_id"]

    browser(run, register)
    event = json.loads((run.path / "browser-event").read_text())
    assert event["kind"] == "matched" and event["untrusted"]
    assert run.cli("get", event["job"])["event"]["event_id"] == event["event_id"]
    print("MCP browser watch delivered after the registering client exited")


def native(run):
    package = ROOT / "macos/FurinSense"
    binary = (
        Path(
            subprocess.check_output(
                ["swift", "build", "--show-bin-path"], cwd=package, text=True
            ).strip()
        )
        / "FurinSense"
    )
    run.process([binary, "serve"], stdout=subprocess.DEVNULL)
    fixture = run.path / "WindowFixture"
    subprocess.run(
        ["swiftc", package / "Tests/Fixtures/WindowFixture.swift", "-o", fixture],
        check=True,
    )
    p = run.process(
        [fixture, "--build-status"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
    )
    window = json.loads(p.stdout.readline())["window_id"]

    def action(command):
        p.stdin.write(command + "\n")
        p.stdin.flush()
        return json.loads(p.stdout.readline())

    wait(lambda: (run.path / "sense.sock").exists())
    assert run.sense("status")["screen_recording"], (
        "grant screen recording to the fixture invocation"
    )
    wait(lambda: run.sense("status")["ocr_ready"], timeout=90)
    run.daemon()
    action("cover")
    wait(lambda: action("state")["cover_in_front"])
    assert run.cli(
        "probe", "visual", "--window", window, "--until", 'text contains "Building"'
    )["matched"]
    client = Client(run)
    assert any(w["window_id"] == window for w in client.call("windows")["windows"])
    assert client.call("locate", {"window_id": window, "text": "Building"})["matches"]
    receiver = run.path / "receiver.py"
    receiver.write_text(
        "import json, sqlite3, sys\n"
        "event = json.load(sys.stdin)\n"
        "assert event['untrusted'] and event['kind'] == 'matched'\n"
        "with sqlite3.connect('receiver.db') as db:\n"
        "    db.execute('CREATE TABLE IF NOT EXISTS receipts(id TEXT PRIMARY KEY)')\n"
        "    first = db.execute('INSERT OR IGNORE INTO receipts VALUES (?)', (event['event_id'],)).rowcount\n"
        "sys.exit(1 if first else 0)\n"
    )
    job = run.cli(
        "watch",
        "visual",
        "--window",
        window,
        "--every",
        "150ms",
        "--confirm",
        "2",
        "--timeout",
        "30s",
        "--until",
        'text contains "Build Succeeded" && stable(250ms)',
        "--wake",
        "shell:/usr/bin/python3 receiver.py",
    )
    wait(lambda: len(run.cli("logs", job["id"])["observations"]) >= 2)
    assert run.cli("get", job["id"])["state"] == "running"
    assert action("succeed")["cover_in_front"]
    post = run.sense("capture", window_id=window, include_image=False)
    print("Covered status OCR:", [line["text"] for line in post["lines"]], flush=True)

    def delivered():
        rows = run.cli("logs", job["id"])["deliveries"]
        return rows[0] if rows and rows[0]["delivered"] else None

    delivery = wait(delivered)
    event = run.cli("get", job["id"])["event"]
    assert action("state")["cover_in_front"] and event["kind"] == "matched"
    with sqlite3.connect(run.path / "receiver.db") as db:
        assert db.execute("SELECT id FROM receipts").fetchall() == [
            (event["event_id"],)
        ]
    assert delivery["event_id"] == event["event_id"] and delivery["attempts"] == 2
    print(
        "Covered Building → Build Succeeded matched with confirm=2; two deliveries produced one receipt"
    )


def installs(run):
    run.env["XDG_CONFIG_HOME"] = str(run.path / ".config")
    run.env["PI_CODING_AGENT_DIR"] = str(run.path / ".pi/agent")

    def check_twice(args):
        first = run.cli(*args)
        second = run.cli(*args)
        return first, second

    args = ["skill", "install", "--target", "all"]
    assert all(f["changed"] for f in run.cli(*args, "--dry-run")["files"])
    assert not (run.path / ".claude").exists()
    first, second = check_twice(args)
    assert len(first["files"]) == 8 and all(not f["changed"] for f in second["files"])
    custom = run.cli("skill", "install", "--dir", run.path / "skills")
    assert (
        Path(custom["files"][0]["path"]).read_bytes()
        == (ROOT / "skills/furin/SKILL.md").read_bytes()
    )
    for target in ("claude", "cursor", "codex", "json"):
        config = run.path / (target + ".config")
        original = (
            "# keep this comment\n[other]\nkeep = true\n"
            if target == "codex"
            else '{"other":{"keep":true}}'
        )
        config.write_text(original)
        cmd = ["mcp", "install", "--target", target, "--config", config]
        assert run.cli(*cmd, "--dry-run")["changed"] and config.read_text() == original
        assert run.cli(*cmd)["changed"]
        before = config.read_bytes()
        assert not run.cli(*cmd)["changed"] and config.read_bytes() == before
        if target == "codex":
            assert (
                original in config.read_text()
                and "[mcp_servers.furin]" in config.read_text()
            )
        else:
            assert json.loads(before)["other"] == {"keep": True}
    assert run.cli("mcp", "install")["mcpServers"]["furin"]["args"] == ["mcp"]
    assert (
        Path(run.cli("extension", "install")["extension_dir"])
        .joinpath("reader.js")
        .exists()
    )
    args = [
        "extension",
        "install",
        "--extension-id",
        "abcdefghijklmnopabcdefghijklmnop",
        "--dir",
        run.path / "hosts",
    ]
    _, ext = check_twice(args)
    assert Path(ext["manifest"]).parent == run.path / "hosts"
    directory = run.path / "agents"
    helper = (
        Path(
            subprocess.check_output(
                ["swift", "build", "--show-bin-path"],
                cwd=ROOT / "macos/FurinSense",
                text=True,
            ).strip()
        )
        / "FurinSense"
    )
    run.env["FURIN_SENSE_BIN"] = str(helper)
    run.env["PATH"] = "/usr/bin:/bin"

    def service(action):
        return run.cli("service", action, "--dir", directory)

    assert not service("status")["loaded"]
    try:
        for _ in range(2):
            status = service("install")
            assert status["loaded"] and status["sense"]["loaded"]
            for item in (status, status["sense"]):
                plist = plistlib.loads(Path(item["path"]).read_bytes())
                paths = plist["EnvironmentVariables"]["PATH"].split(":")
                assert str(run.path / ".local/bin") in paths and "/opt/homebrew/bin" in paths
                assert len(paths) == len(set(paths))
        assert (
            service("status")["path"] == status["path"]
            and Path(status["path"]).parent == directory
        )
    finally:
        service("uninstall")
    status = service("status")
    assert not status["loaded"] and not status["sense"]["installed"]
    print(
        "Skill, JSON/TOML config, extension export and two scoped LaunchAgents verified"
    )


if __name__ == "__main__":
    suites = {
        "protocol": protocol,
        "wait": short_wait,
        "native": native,
        "browser": chrome,
        "installs": installs,
    }
    parser = argparse.ArgumentParser()
    parser.add_argument("suite", choices=suites)
    parser.add_argument(
        "--validate-schemas",
        action="store_true",
        help="also run the jsonschema package's independent validator",
    )
    options = parser.parse_args()
    with (
        tempfile.TemporaryDirectory(dir="/tmp", prefix="furin-accept-") as directory,
        ExitStack() as stack,
    ):
        run = Run(directory, stack)
        run.env.update({"HOME": directory, "CODEX_HOME": str(run.path / ".codex")})
        if options.suite == "protocol":
            protocol(run, options.validate_schemas)
        else:
            suites[options.suite](run)
