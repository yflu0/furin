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
    execute(argv, cwd, input, None).await
}

pub fn tool_path() -> Result<std::ffi::OsString> {
    let current = std::env::var_os("PATH").unwrap_or_default();
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    build_path(&current, home.as_deref())
}
fn build_path(current: &std::ffi::OsStr, home: Option<&Path>) -> Result<std::ffi::OsString> {
    let mut dirs = Vec::new();
    for dir in std::env::split_paths(current)
        .chain(home.map(|h| h.join(".local/bin")))
        .chain(["/opt/homebrew/bin", "/opt/homebrew/sbin", "/usr/local/bin"].map(Into::into))
        .chain(home.map(|h| h.join(".cargo/bin")))
        .chain(
            [
                "/Applications/WezTerm.app/Contents/MacOS",
                "/Applications/kitty.app/Contents/MacOS",
            ]
            .map(Into::into),
        )
        .chain(["/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(Into::into))
    {
        if dir.is_absolute() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    Ok(std::env::join_paths(dirs)?)
}
pub async fn run_wake(
    argv: &[String],
    cwd: &Path,
    input: &[u8],
) -> Result<(ExitStatus, Vec<u8>, Vec<u8>)> {
    execute(argv, cwd, input, Some(tool_path()?)).await
}
async fn execute(
    argv: &[String],
    cwd: &Path,
    input: &[u8],
    path: Option<std::ffi::OsString>,
) -> Result<(ExitStatus, Vec<u8>, Vec<u8>)> {
    ensure!(!argv.is_empty(), "missing executable");
    let mut c = Command::new(&argv[0]);
    if let Some(path) = path {
        c.env("PATH", path);
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn minimal_path_gains_user_and_package_tools() {
        let path = build_path(
            "/usr/bin:/bin:/bin:.".as_ref(),
            Some(Path::new("/tmp/demo")),
        )
        .unwrap();
        let dirs = std::env::split_paths(&path).collect::<Vec<_>>();
        assert!(
            dirs.contains(&"/tmp/demo/.local/bin".into())
                && dirs.contains(&"/opt/homebrew/bin".into())
        );
        assert_eq!(
            dirs.iter()
                .filter(|p| p.as_path() == Path::new("/bin"))
                .count(),
            1
        );
    }
}
