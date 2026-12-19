use anyhow::Result;
use std::path::{Path, PathBuf};

pub struct Bundle {
    pub helper: PathBuf,
    pub daemon: PathBuf,
    pub extension: PathBuf,
}

/// Resolve resources relative to the installed CLI, including a Homebrew bin symlink.
pub fn locate(executable: &Path) -> Result<Option<Bundle>> {
    let exe = executable.canonicalize()?;
    let Some(contents) = exe.ancestors().nth(3) else {
        return Ok(None);
    };
    let inside = contents.ends_with("Contents")
        && contents
            .parent()
            .and_then(Path::extension)
            .is_some_and(|ext| ext == "app")
        && exe.parent() == Some(contents.join("Resources/bin").as_path());
    Ok(inside.then(|| Bundle {
        helper: contents.join("MacOS/FurinSense"),
        daemon: contents.join("Resources/bin/furind"),
        extension: contents.join("Resources/chrome-extension"),
    }))
}

pub fn daemon_executable() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(match locate(&exe)? {
        Some(bundle) => bundle.daemon,
        None => exe,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};
    #[test]
    fn resolves_packaged_cli_through_external_symlink() {
        let temp = tempfile::tempdir().unwrap();
        let contents = temp.path().join("Test App.app/Contents");
        let bin = contents.join("Resources/bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("furin"), []).unwrap();
        let link = temp.path().join("furin");
        symlink(bin.join("furin"), &link).unwrap();
        let bundle = locate(&link).unwrap().unwrap();
        let dir = contents.canonicalize().unwrap();
        assert_eq!(bundle.helper, dir.join("MacOS/FurinSense"));
        assert_eq!(bundle.daemon, dir.join("Resources/bin/furind"));
        assert_eq!(bundle.extension, dir.join("Resources/chrome-extension"));
    }
    #[test]
    fn standalone_cli_has_no_bundle() {
        assert!(locate(&std::env::current_exe().unwrap()).unwrap().is_none());
    }
}
