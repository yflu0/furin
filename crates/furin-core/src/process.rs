use anyhow::{ensure, Result};
use std::{
    path::Path,
    process::{ExitStatus, Stdio},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
};

pub const MAX_BYTES: u64 = 1024 * 1024;
pub async fn bounded(reader: impl AsyncRead + Unpin) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(MAX_BYTES + 1).read_to_end(&mut bytes).await?;
    ensure!(bytes.len() <= MAX_BYTES as usize, "output exceeds limit");
    Ok(bytes)
}
/// Kill the private process group when a timeout drops the sampling future.
struct Group(i32);
impl Drop for Group {
    fn drop(&mut self) {
        unsafe { libc::kill(-self.0, libc::SIGKILL) };
    }
}
pub async fn run(
    argv: &[String],
    cwd: &Path,
    input: &[u8],
) -> Result<(ExitStatus, Vec<u8>, Vec<u8>)> {
    ensure!(!argv.is_empty(), "missing executable");
    let mut c = Command::new(&argv[0]);
    c.args(&argv[1..])
        .current_dir(cwd)
        .process_group(0)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut c = c.spawn()?;
    let _group = Group(c.id().unwrap() as i32);
    let mut stdin = c.stdin.take().unwrap();
    let stdout = c.stdout.take().unwrap();
    let stderr = c.stderr.take().unwrap();
    let write = async move {
        if !input.is_empty() {
            stdin.write_all(input).await?;
        }
        drop(stdin);
        Ok::<_, anyhow::Error>(())
    };
    let (_, out, err, status) = tokio::try_join!(write, bounded(stdout), bounded(stderr), async {
        Ok(c.wait().await?)
    })?;
    Ok((status, out, err))
}
