use anyhow::{bail, ensure, Context, Result};
use furin_core::{
    condition::{Condition, History},
    store::Store,
    Job, Probe,
};
use furin_probes::Configured;
use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    io::ErrorKind,
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
};
type Db = Arc<Mutex<Store>>;
const FRAME: u64 = 12 * 1024 * 1024;
pub fn private_dir(root: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(root)?;
    let m = fs::symlink_metadata(root)?;
    ensure!(
        m.is_dir() && m.uid() == unsafe { libc::geteuid() },
        "invalid state directory owner or type"
    );
    ensure!(
        m.mode() & 0o077 == 0,
        "state directory must be private (0700)"
    );
    Ok(())
}
async fn line(io: impl AsyncRead + Unpin) -> Result<Value> {
    let mut data = Vec::new();
    let len = BufReader::new(io.take(FRAME))
        .read_until(b'\n', &mut data)
        .await?;
    ensure!(
        len > 0 && data.last() == Some(&b'\n'),
        "incomplete RPC frame"
    );
    Ok(serde_json::from_slice(&data)?)
}
async fn send(io: &mut UnixStream, v: &Value) -> Result<()> {
    let mut data = serde_json::to_vec(v)?;
    data.push(b'\n');
    ensure!(data.len() <= FRAME as usize, "RPC response too large");
    io.write_all(&data).await?;
    Ok(())
}
fn peer(s: &UnixStream) -> Result<()> {
    ensure!(
        s.peer_cred()?.uid() == unsafe { libc::geteuid() },
        "unexpected peer UID"
    );
    Ok(())
}

pub async fn call(root: &Path, method: &str, params: Value) -> Result<Value> {
    let mut sock = UnixStream::connect(root.join("furin.sock")).await?;
    peer(&sock)?;
    send(
        &mut sock,
        &json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}),
    )
    .await?;
    let v = line(sock).await?;
    ensure!(
        v["id"] == 1 && v["jsonrpc"] == "2.0",
        "invalid RPC response"
    );
    if let Some(e) = v.get("error") {
        bail!("{}", e["message"].as_str().unwrap_or("RPC failure"));
    }
    v.get("result").cloned().context("missing result")
}
pub async fn ensure_daemon(root: &Path) -> Result<()> {
    private_dir(root)?;
    let path = root.join("furin.sock");
    match UnixStream::connect(&path).await {
        Ok(s) => return peer(&s),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {}
        Err(e) => return Err(e.into()),
    }
    let mut process = std::process::Command::new(crate::bundle::daemon_executable()?);
    use std::os::unix::process::CommandExt;
    // Detach from the invoking terminal; launchd runs the foreground entry directly.
    unsafe {
        process.pre_exec(|| {
            if libc::setsid() < 0 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    let child = process
        .arg("daemon")
        .env("FURIN_HOME", root)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let mut child = child;
        let _ = child.wait();
    });
    for _ in 0..100 {
        if let Ok(s) = UnixStream::connect(&path).await {
            return peer(&s);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    bail!("daemon startup failed")
}
fn validate(j: &Job) -> Result<()> {
    j.validate()?;
    furin_probes::validate(&j.probe)?;
    for w in &j.wake {
        furin_wake::validate(w)?;
    }
    Ok(())
}
async fn rpc(db: &Db, http: &furin_probes::HttpClient, method: &str, p: Value) -> Result<Value> {
    let job_id = p["id"].as_str().unwrap_or_default();
    match method {
        "ping" => Ok(json!({"pid":std::process::id(),"version":env!("CARGO_PKG_VERSION")})),
        "watch" | "probe" => {
            let j: Job = serde_json::from_value(p)?;
            validate(&j)?;
            if method == "watch" {
                return Ok(json!({"id":db.lock().unwrap().add(&j)?}));
            }
            let c = Condition::parse(&j.condition)?;
            let probe = Configured::new(j.probe, http.clone());
            let o = tokio::time::timeout(
                Duration::from_millis(j.sample_timeout.min(j.timeout) as u64),
                probe.sample(),
            )
            .await??;
            let matched = History::default().observe(&c, &o, j.confirm, j.cooldown);
            Ok(json!({"matched":matched,"observation":o}))
        }
        "status" => db.lock().unwrap().status(),
        "list" => Ok(json!(db.lock().unwrap().list()?)),
        "get" => db.lock().unwrap().get(job_id),
        "logs" => db.lock().unwrap().logs(job_id),
        "cancel" => {
            let mut db = db.lock().unwrap();
            let ids = if p["all"] == true {
                db.list()?
                    .into_iter()
                    .filter(|v| matches!(v["state"].as_str(), Some("running" | "suspended")))
                    .map(|v| v["id"].as_str().unwrap().to_string())
                    .collect()
            } else {
                vec![job_id.to_string()]
            };
            let mut count = 0;
            for id in ids {
                count += usize::from(db.finish(&id, "cancelled")?);
            }
            Ok(json!({"cancelled":count}))
        }
        "purge" => Ok(json!({"purged":db.lock().unwrap().purge()?})),
        _ => bail!("unknown method"),
    }
}
fn rpc_error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
async fn dispatch(
    db: &Db,
    http: &furin_probes::HttpClient,
    wake: &tokio::sync::Notify,
    request: Value,
) -> Option<Value> {
    let id = &request["id"];
    let method = request["method"].as_str();
    if request["jsonrpc"] != "2.0"
        || method.is_none()
        || !(id.is_null() || id.is_string() || id.is_number())
    {
        return Some(rpc_error(&Value::Null, -32600, "invalid request"));
    }
    let method = method.unwrap();
    let response = if !matches!(
        method,
        "ping" | "status" | "probe" | "watch" | "list" | "get" | "logs" | "cancel" | "purge"
    ) {
        rpc_error(id, -32601, "unknown method")
    } else if request.get("params").is_some_and(|p| !p.is_object()) {
        rpc_error(id, -32602, "expected named parameters")
    } else {
        match rpc(db, http, method, request["params"].clone()).await {
            Ok(value) => {
                if matches!(method, "watch" | "cancel") {
                    wake.notify_one();
                }
                json!({"jsonrpc":"2.0","id":id,"result":value})
            }
            Err(e) if e.downcast_ref::<furin_core::ProbeError>().is_some() => {
                rpc_error(id, -32001, &e.to_string())
            }
            Err(e) if e.downcast_ref::<serde_json::Error>().is_some() => {
                rpc_error(id, -32602, "invalid parameters")
            }
            Err(_) => rpc_error(
                id,
                -32000,
                "operation failed; check arguments and target availability",
            ),
        }
    };
    request.get("id").map(|_| response)
}
async fn handle(
    mut sock: UnixStream,
    db: Db,
    http: furin_probes::HttpClient,
    wake: Arc<tokio::sync::Notify>,
) -> Result<()> {
    peer(&sock)?;
    let request = tokio::time::timeout(Duration::from_secs(10), line(&mut sock)).await?;
    let response = match request {
        Err(_) => Some(rpc_error(&Value::Null, -32700, "invalid JSON frame")),
        Ok(Value::Array(items)) if items.is_empty() => {
            Some(rpc_error(&Value::Null, -32600, "empty batch"))
        }
        Ok(Value::Array(items)) => {
            let mut responses = Vec::new();
            let mut bytes = 0;
            for item in items {
                if let Some(response) = dispatch(&db, &http, &wake, item).await {
                    bytes += serde_json::to_vec(&response)?.len() + 1;
                    ensure!(bytes < FRAME as usize, "batch response exceeds limit");
                    responses.push(response);
                }
            }
            (!responses.is_empty()).then_some(Value::Array(responses))
        }
        Ok(v) => dispatch(&db, &http, &wake, v).await,
    };
    if let Some(v) = response {
        send(&mut sock, &v).await?;
    }
    Ok(())
}
#[derive(Clone)]
struct Runtime(furin_probes::HttpClient);
impl furin_core::scheduler::Runtime for Runtime {
    fn probe(&self, spec: furin_core::ProbeSpec) -> impl Probe + 'static {
        Configured::new(spec, self.0.clone())
    }
    async fn deliver(&self, target: &furin_core::Wake, event: &furin_core::Event) -> Result<()> {
        furin_wake::deliver(&self.0, target, event).await
    }
}
pub async fn serve(root: &Path) -> Result<()> {
    private_dir(root)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(root.join("daemon.lock"))?;
    ensure!(
        unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0,
        "daemon already running"
    );
    let path = root.join("furin.sock");
    if let Ok(m) = fs::symlink_metadata(&path) {
        ensure!(
            m.file_type().is_socket() && m.uid() == unsafe { libc::geteuid() },
            "unexpected socket path"
        );
        fs::remove_file(&path)?;
    }
    unsafe { libc::umask(0o077) };
    let db = Arc::new(Mutex::new(Store::open(root)?));
    let http = furin_probes::client()?;
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let wake = Arc::new(tokio::sync::Notify::new());
    let mut scheduler = tokio::spawn(furin_core::scheduler::schedule(
        db.clone(),
        Runtime(http.clone()),
        wake.clone(),
    ));
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    loop {
        tokio::select! {
            r = &mut scheduler => return r?,
            _ = term.recv() => break,
            _ = tokio::signal::ctrl_c() => break,
            r = listener.accept() => {
                let (stream,_) = r?;
                let db = db.clone();
                let http = http.clone();
                let wake = wake.clone();
                tokio::spawn(async move { let _ = handle(stream,db,http,wake).await; });
            }
        }
    }
    scheduler.abort();
    fs::remove_file(path)?;
    Ok(())
}
