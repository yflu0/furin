use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    os::{
        fd::AsRawFd,
        unix::fs::{FileTypeExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::UnixListener,
};
const MAX: usize = 1024 * 1024;
async fn read_frame(r: &mut (impl AsyncRead + Unpin)) -> Result<Value> {
    let mut prefix = [0; 4];
    r.read_exact(&mut prefix).await?;
    let n = u32::from_ne_bytes(prefix) as usize;
    ensure!((1..=MAX).contains(&n), "invalid native frame size");
    let mut data = vec![0; n];
    r.read_exact(&mut data).await?;
    Ok(serde_json::from_slice(&data)?)
}
async fn write_frame(w: &mut (impl AsyncWrite + Unpin), value: &Value) -> Result<()> {
    let data = serde_json::to_vec(value)?;
    ensure!(data.len() <= MAX, "native frame too large");
    w.write_all(&(data.len() as u32).to_ne_bytes()).await?;
    w.write_all(&data).await?;
    w.flush().await?;
    Ok(())
}
async fn relay(
    listener: UnixListener,
    mut input: impl AsyncRead + Unpin,
    mut output: impl AsyncWrite + Unpin,
) -> Result<()> {
    loop {
        let (mut sock, _) = tokio::select! {s=listener.accept()=>s?,b=input.read_u8()=>{if matches!(b,Err(ref e) if e.kind()==std::io::ErrorKind::UnexpectedEof){return Ok(())}anyhow::bail!("unexpected native input");}};
        if sock.peer_cred()?.uid() != unsafe { libc::geteuid() } {
            continue;
        }
        let mut buf = Vec::new();
        let mut reader = BufReader::new((&mut sock).take(MAX as u64));
        let read = reader.read_until(10, &mut buf);
        // A malformed local request must not disturb the extension connection.
        if !matches!(
            tokio::time::timeout(Duration::from_secs(2), read).await,
            Ok(Ok(_))
        ) || buf.last() != Some(&10)
        {
            continue;
        }
        let Ok(mut v) = serde_json::from_slice::<Value>(&buf) else {
            continue;
        };
        if v["jsonrpc"] != "2.0" || v["method"] != "observe" || !v["params"].is_object() {
            continue;
        }
        let local = v["id"].clone();
        v["id"] = json!(furin_core::id("nm"));
        write_frame(&mut output, &v).await?;
        let mut reply =
            tokio::time::timeout(Duration::from_secs(20), read_frame(&mut input)).await??;
        ensure!(
            reply["id"] == v["id"] && reply["jsonrpc"] == "2.0" && reply.get("result").is_some(),
            "unexpected native reply"
        );
        reply["id"] = local;
        let mut bytes = serde_json::to_vec(&reply)?;
        bytes.push(10);
        let _ = tokio::time::timeout(Duration::from_secs(2), sock.write_all(&bytes)).await;
    }
}
pub async fn host(root: &Path) -> Result<()> {
    crate::daemon::private_dir(root)?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(root.join("browser.lock"))?;
    ensure!(
        unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0,
        "native host already connected"
    );
    let path = root.join("browser.sock");
    if let Ok(meta) = fs::symlink_metadata(&path) {
        ensure!(
            meta.file_type().is_socket(),
            "unexpected browser socket path"
        );
        fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let result = relay(listener, tokio::io::stdin(), tokio::io::stdout()).await;
    let _ = fs::remove_file(path);
    result
}
pub fn manifest_path(home: &Path) -> PathBuf {
    home.join("Library/Application Support/Google/Chrome/NativeMessagingHosts/sh.furin.bridge.json")
}
pub fn manifest() -> Result<PathBuf> {
    Ok(manifest_path(Path::new(
        &std::env::var_os("HOME").context("missing HOME")?,
    )))
}
fn quote(path: &Path) -> Result<String> {
    Ok(format!(
        "'{}'",
        path.to_str()
            .context("invalid path")?
            .replace('\'', "'\"'\"'")
    ))
}
fn atomic(path: &Path, data: &[u8], mode: u32) -> Result<()> {
    let tmp = path.with_extension(furin_core::id("tmp"));
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    fs::rename(tmp, path)?;
    Ok(())
}
pub(super) const ASSETS: [(&str, &[u8]); 3] = [
    (
        "manifest.json",
        include_bytes!("../../../extension/chrome/manifest.json").as_slice(),
    ),
    (
        "background.js",
        include_bytes!("../../../extension/chrome/background.js").as_slice(),
    ),
    (
        "reader.js",
        include_bytes!("../../../extension/chrome/reader.js").as_slice(),
    ),
];

pub fn install(root: &Path, id: Option<&str>, dir: Option<&Path>) -> Result<Value> {
    if let Some(id) = id {
        ensure!(
            id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b)),
            "invalid Chrome extension ID"
        );
    }
    crate::daemon::private_dir(root)?;
    let shim = root.join("bridge-nm");
    let script = format!(
        "#!/bin/sh\nexport FURIN_HOME={}\nexec {} bridge-nm \"$@\"\n",
        quote(root)?,
        quote(&std::env::current_exe()?)?
    );
    let file = match dir {
        Some(path) => path.join("sh.furin.bridge.json"),
        None => manifest()?,
    };
    let bundled = furin_cli::bundle::locate(&std::env::current_exe()?)?;
    let extension = match &bundled {
        Some(bundle) => bundle.extension.clone(),
        None => root.join("chrome"),
    };

    for (name, data) in ASSETS {
        if bundled.is_some() {
            ensure!(
                fs::read(extension.join(name))? == data,
                "bundled extension differs from this executable"
            );
        } else {
            crate::install::owned_file(&extension.join(name), data, true)?;
        }
    }
    let Some(id) = id else {
        if bundled.is_none() {
            for (name, data) in ASSETS {
                crate::install::owned_file(&extension.join(name), data, false)?;
            }
        }
        return Ok(
            json!({"extension_dir":extension,"instructions":"Load extension_dir unpacked in chrome://extensions, then run furin extension install --extension-id ID with its displayed ID."}),
        );
    };
    let host = json!({"name":"sh.furin.bridge","description":"Furin read-only tab observations","path":shim,"type":"stdio","allowed_origins":[format!("chrome-extension://{id}/")]});
    let bytes = serde_json::to_vec_pretty(&host)?;
    crate::install::owned_file(&file, &bytes, true)?;
    match crate::install::existing(&shim)? {
        Some(old) => ensure!(
            old == script.as_bytes(),
            "existing native host shim differs"
        ),
        None => atomic(&shim, script.as_bytes(), 0o700)?,
    }
    if bundled.is_none() {
        for (name, data) in ASSETS {
            crate::install::owned_file(&extension.join(name), data, false)?;
        }
    }
    crate::install::owned_file(&file, &bytes, false)?;
    Ok(
        json!({"manifest":file,"shim":shim,"extension_dir":extension,"instructions":"In chrome://extensions enable Developer mode, load extension_dir as unpacked, then click Furin on the tab to observe. Use the extension ID shown for that directory when registering the host."}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn frames_round_trip_unicode_and_consecutive_messages() {
        let (mut a, mut b) = tokio::io::duplex(512);
        for v in [json!({"text":"成功"}), json!({})] {
            write_frame(&mut a, &v).await.unwrap();
            assert_eq!(read_frame(&mut b).await.unwrap(), v);
        }
    }
    #[tokio::test]
    async fn frames_reject_bad_lengths_truncation_and_json() {
        for bytes in [
            0u32.to_ne_bytes().to_vec(),
            ((MAX + 1) as u32).to_ne_bytes().to_vec(),
            [4u32.to_ne_bytes().as_slice(), b"{}"].concat(),
            [1u32.to_ne_bytes().as_slice(), b"?"].concat(),
        ] {
            assert!(read_frame(&mut bytes.as_slice()).await.is_err());
        }
    }
    #[tokio::test]
    async fn native_relay_correlates_local_and_extension_requests() {
        let dir = tempfile::Builder::new().tempdir_in("/tmp").unwrap();
        let path = dir.path().join("b.sock");
        let l = UnixListener::bind(&path).unwrap();
        let (mut client, host) = tokio::io::duplex(4096);
        let (r, w) = tokio::io::split(host);
        let task = tokio::spawn(relay(l, r, w));
        let request = tokio::spawn(async move {
            furin_sense_client::call(&path, "observe", json!({"read":{"op":"list_tabs"}}))
                .await
                .unwrap()
        });
        let msg = read_frame(&mut client).await.unwrap();
        assert_eq!(msg["method"], "observe");
        assert_ne!(msg["id"], 1);
        write_frame(
            &mut client,
            &json!({"jsonrpc":"2.0","id":msg["id"],"result":{"tabs":[]}}),
        )
        .await
        .unwrap();
        assert_eq!(request.await.unwrap(), json!({"tabs":[]}));
        drop(client);
        task.await.unwrap().unwrap();
    }
}
