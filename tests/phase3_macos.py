"""Live macOS checks. Build furin and FurinSense first. Uses only test-owned targets."""
import argparse
from contextlib import ExitStack
import http.server
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import threading
import time
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
CLI = Path(os.environ.get("FURIN_TEST_CLI", ROOT / "target/debug/furin"))
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"


def wait(check, timeout=30):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = check()
        if value:
            return value
        time.sleep(.08)
    raise RuntimeError("verification timed out")


class Run:
    def __init__(self, directory, stack):
        self.path = Path(directory)
        self.stack = stack
        self.env = {**os.environ, "FURIN_HOME": directory}
        self.env["FURIN_CDP_PROFILE"] = str(self.path / "profile")

    def process(self, args, **kwargs):
        p = subprocess.Popen(args, env=kwargs.pop("env",self.env), cwd=self.path, stderr=subprocess.DEVNULL, **kwargs)
        def close():
            if p.poll() is None:
                p.terminate()
                try:
                    p.wait(5)
                except subprocess.TimeoutExpired:
                    p.kill()
                    p.wait()
        self.stack.callback(close)
        return p

    def cli(self, *args):
        p = subprocess.run([CLI, "--json", *map(str, args)], cwd=self.path, env=self.env,
                           capture_output=True, timeout=75)
        result = json.loads(p.stdout)
        if p.returncode:
            raise RuntimeError(f"CLI exit {p.returncode}: {result}")
        return result

    def daemon(self):
        self.process([CLI, "daemon"], stdout=subprocess.DEVNULL)
        wait(lambda: (self.path / "furin.sock").exists())

    def sense(self, method, **params):
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(60)
            s.connect(str(self.path / "sense.sock"))
            s.sendall(json.dumps(dict(jsonrpc="2.0", id=1, method=method, params=params)).encode() + b"\n")
            reply = json.loads(s.makefile("rb").readline())
            if "error" in reply:
                raise RuntimeError(reply["error"]["message"])
            return reply["result"]


def native(run):
    package = ROOT / "macos/FurinSense"
    binary = Path(subprocess.check_output(["swift", "build", "--show-bin-path"], cwd=package, text=True).strip()) / "FurinSense"
    fixture = run.path / "WindowFixture"
    subprocess.run(["swiftc", package / "Tests/Fixtures/WindowFixture.swift", "-o", fixture], check=True)
    start = time.monotonic()
    run.process([binary, "serve"], stdout=subprocess.DEVNULL)
    proc = run.process([fixture], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    window = json.loads(proc.stdout.readline())["window_id"]
    def action(name):
        proc.stdin.write(name + "\n")
        proc.stdin.flush()
        return json.loads(proc.stdout.readline())
    wait(lambda: (run.path / "sense.sock").exists())
    status = run.sense("status")
    print("permissions", status, flush=True)
    assert (run.path / "sense.sock").stat().st_mode & 0o777 == 0o600
    wait(lambda: any(v["window_id"] == window for v in run.cli("windows")["windows"]))
    def capture():
        start = time.monotonic()
        data = run.sense("capture", window_id=window, include_image=False)
        words = [line["text"] for line in data["lines"]]
        print("capture", data["width"], data["height"], words, data["dhash"],
              round(data["vision_ms"], 1), round(1000*(time.monotonic()-start), 1), flush=True)
        return data
    wait(lambda: run.sense("status").get("ocr_ready"),timeout=90)
    print("resident ready after",round(time.monotonic()-start,2),"s",flush=True)
    # WindowServer may still be drawing the opening transition after Vision is ready.
    previous = capture()
    def settled():
        nonlocal previous
        current = capture()
        steady = all(current[k] == previous[k] for k in ("width", "height", "dhash"))
        previous = current
        return current if steady else None
    visible = wait(settled)
    action("cover")
    wait(lambda: action("state")["cover_in_front"])
    for _ in range(3):
        covered = capture()
        assert covered["dhash"] == visible["dhash"]
        assert all(w in [l["text"] for l in covered["lines"]] for w in ("构建中", "打包成功", "Build Failed", "Success"))
    run.daemon()
    watch = run.cli("watch", "visual", "--window", window, "--every", "150ms", "--until",
                    'text contains "Build Failed" && stable(250ms)', "--timeout", "20s", "--wake", "shell:cat > received")
    wait(lambda: (run.path/"received").exists())
    assert run.cli("get", watch["id"])["state"] == "matched"
    before = run.cli("locate", "--window", window, "--text", "Success")["matches"][0]
    def anchored():
        result = run.cli("probe", "visual", "--window", window, "--anchor", "Success",
                         "--region=-0.02,-0.02,0.35,0.18", "--until", 'text contains "Success"')
        assert result["matched"] and "Failed" not in result["observation"]["text"]
    anchored()
    action("move")
    after = wait(lambda: next((b for b in run.cli("locate", "--window", window, "--text", "Success")["matches"] if b["x"] > before["x"]+.025), None))
    print("covered watch matched; anchor x",before["x"],after["x"],flush=True)
    anchored()
    action("minimize")
    wait(lambda: action("state")["minimized"])
    paused = run.cli("watch", "visual", "--window", window, "--every", "150ms", "--timeout", "15s",
                     "--until", 'text contains "Success"')
    wait(lambda: run.cli("get", paused["id"])["state"] == "suspended", timeout=8)
    action("restore")
    wait(lambda: run.cli("get", paused["id"])["state"] == "matched", timeout=12)
    print("anchor-relative crop followed text; minimized watch suspended and resumed", flush=True)
    if status["accessibility"]:
        ax = run.cli("probe","ax","--window",window,"--until",'text contains "Success"')
        assert ax["matched"]
        print("AX read matched",flush=True)


def browser(run, register=None):
    ready = threading.Event()
    loaded = threading.Event()
    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args): pass
        def do_GET(self):
            if self.path == "/watch":
                loaded.set()
            status = {"/unauthorized": 401, "/redirect": 302}.get(self.path, 200)
            if self.path in ("/state","/unauthorized"):
                body=json.dumps({"ready":ready.is_set()}).encode()
                mime="application/json"
            else:
                body=b'<title>Fixture</title><div id="phase">Watching</div><script>setInterval(()=>fetch("/state").then(r=>r.json()),500)</script>'
                mime="text/html"
            self.send_response(status)
            if status == 302:
                self.send_header("Location", "/login")
            self.send_header("Cache-Control", "no-store")
            self.send_header("Content-Type",mime)
            self.send_header("Content-Length",str(len(body)))
            self.end_headers()
            self.wfile.write(body)
    server=http.server.ThreadingHTTPServer(("127.0.0.1",0),Handler)
    run.stack.callback(server.server_close)
    threading.Thread(target=server.serve_forever,daemon=True).start()
    run.stack.callback(server.shutdown)
    origin=f"http://127.0.0.1:{server.server_port}"
    profile=run.path/"profile"
    proc=run.process([CHROME,f"--user-data-dir={profile}","--remote-debugging-port=0","--no-first-run",
                      "--no-default-browser-check","--disable-background-networking","--disable-sync","--no-proxy-server",origin+"/watch"],stdout=subprocess.DEVNULL,
                     env={**run.env,"HOME":os.environ["HOME"]})
    wait(lambda: (profile/"DevToolsActivePort").is_file())
    port=(profile/"DevToolsActivePort").read_text().splitlines()[0]
    debug=f"http://127.0.0.1:{port}"
    open_local=urllib.request.build_opener(urllib.request.ProxyHandler({})).open
    def pages():
        return json.load(open_local(debug+"/json/list",timeout=3))
    target=wait(lambda: next((p for p in pages() if p["url"]==origin+"/watch"),None))
    assert loaded.wait(12), "Chrome did not reach its loopback fixture"
    wait(lambda: any(p["id"] == target["id"] and p["title"] == "Fixture" for p in pages()), timeout=12)
    second=json.load(open_local(urllib.request.Request(debug+"/json/new?"+origin+"/other",method="PUT")))
    for tab in [target,second]:
        open_local(debug+"/json/activate/"+tab["id"]).read()
    run.daemon()
    def probe(*op,endpoint=debug):
        return run.cli("probe","browser","--cdp",endpoint,"--target-id",target["id"],*op)
    assert probe("--eval","document.visibilityState")["observation"]["text"]=="hidden"
    assert probe("--selector","#phase",endpoint=target["webSocketDebuggerUrl"])["observation"]["text"]=="Watching"
    assert probe("--eval",'fetch("/state")',endpoint="auto")["observation"]["value"]["json"]=={"ready":False}
    observed=probe("--capture-response","/state")
    assert observed["observation"]["value"]["status"]==200
    assert observed["observation"]["value"]["json"] == {"ready": False}
    if register:
        job = {"id": register(target["id"], run.path)}
    else:
        job=run.cli("watch","browser","--cdp","auto","--url-match","/watch$","--fetch","/state","--until","json($.ready) == true",
                    "--every","150ms","--timeout","20s","--wake","shell:cat > browser-event")
    wait(lambda: run.cli("logs",job["id"])["observations"])
    ready.set()
    wait(lambda: (run.path/"browser-event").exists())
    assert run.cli("get",job["id"])["state"]=="matched"
    for path in ("/unauthorized", "/redirect"):
        denied=run.cli("watch","browser","--cdp",debug,"--target-id",target["id"],"--fetch",path)
        wait(lambda: run.cli("get",denied["id"])["state"]=="failed")
        assert run.cli("get",denied["id"])["event"]["result"]["reason"]=="auth_expired"
    print("Chrome background hidden; selector, isolated-world fetch, response JSON, watch, shell delivery, 401 and 302 verified",flush=True)
    assert proc.poll() is None


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("suite",choices=["native","browser"])
    suite=parser.parse_args().suite
    with tempfile.TemporaryDirectory(dir="/tmp",prefix="furin-check-") as directory, ExitStack() as stack:
        {"native":native,"browser":browser}[suite](Run(directory,stack))
