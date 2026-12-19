use anyhow::Result;
use furin_core::process::run;
use std::{path::Path, process::ExitStatus};

#[cfg(target_os = "macos")]
const PROFILE: &str = r#"(version 1)
(allow default)
(deny file-write*)
(allow file-write-data (literal "/dev/null"))
(deny appleevent-send)
(deny signal (target others))
(deny mach-lookup (global-name "com.apple.windowserver.active"))
"#;

pub async fn sample(argv: &[String], cwd: &Path) -> Result<(ExitStatus, Vec<u8>, Vec<u8>)> {
    #[cfg(target_os = "macos")]
    {
        use std::{env, io, os::unix::fs::PermissionsExt};
        let name = argv
            .first()
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let executable = if name.contains('/') {
            Some(cwd.join(name))
        } else {
            env::split_paths(&env::var_os("PATH").unwrap_or_default())
                .map(|dir| cwd.join(dir).join(name))
                .find(|p| {
                    p.metadata()
                        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                })
        }
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        if !executable.is_file() {
            return Err(io::Error::from(io::ErrorKind::NotFound).into());
        }
        let mut args = vec![
            "/usr/bin/sandbox-exec".to_owned(),
            "-p".into(),
            PROFILE.into(),
            executable
                .to_str()
                .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?
                .into(),
        ];
        args.extend_from_slice(&argv[1..]);
        run(&args, cwd, &[]).await
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (argv, cwd);
        anyhow::bail!("read-only command probes require macOS");
    }
}
