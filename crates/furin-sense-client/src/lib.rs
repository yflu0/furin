//! Same-user, bounded JSON-RPC calls to independently supervised local helpers.
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
};
pub const RPC_SCHEMA: &str = include_str!("../../../proto/sense-rpc.schema.json");
pub fn root() -> Result<PathBuf> {
    let p = std::env::var_os("FURIN_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".furin")))
        .context("state directory unavailable")?;
    ensure!(p.is_absolute(), "expected absolute state directory");
    Ok(p)
}
pub async fn call(socket: &Path, method: &str, params: Value) -> Result<Value> {
    tokio::time::timeout(Duration::from_secs(45), async {
        let mut s = UnixStream::connect(socket)
            .await
            .context("helper unavailable")?;
        ensure!(
            s.peer_cred()?.uid() == unsafe { libc::geteuid() },
            "unexpected peer UID"
        );
        let mut bytes =
            serde_json::to_vec(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}))?;
        bytes.push(10);
        s.write_all(&bytes).await?;
        let mut out = Vec::new();
        BufReader::new(s.take(12 * 1024 * 1024))
            .read_until(10, &mut out)
            .await?;
        ensure!(out.last() == Some(&10), "incomplete helper response");
        let r: Value = serde_json::from_slice(&out)?;
        ensure!(
            r["id"] == 1 && r["jsonrpc"] == "2.0",
            "invalid helper response"
        );
        if let Some(err) = r.get("error") {
            let code = err["message"].as_str().unwrap_or("");
            bail!(
                "{}",
                match code {
                    "permission_denied"
                    | "locked"
                    | "minimized"
                    | "offscreen"
                    | "window_unavailable"
                    | "auth_expired"
                    | "target_lost"
                    | "notification_bundle_required" => code,
                    _ => "helper operation failed",
                }
            );
        }
        r.get("result").cloned().context("missing helper response")
    })
    .await?
}
pub async fn sense(method: &str, params: Value) -> Result<Value> {
    call(&root()?.join("sense.sock"), method, params).await
}
