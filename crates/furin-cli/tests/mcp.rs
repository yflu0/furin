use std::{path::Path, process::Command};

// Exercise the shipped binary and its stdio transport without network dependencies.
#[test]
fn stdio_handshake_and_job_lifecycle() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/phase4_macos.py");
    let output = Command::new("python3")
        .arg(script)
        .arg("protocol")
        .env("FURIN_TEST_CLI", env!("CARGO_BIN_EXE_furin"))
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
