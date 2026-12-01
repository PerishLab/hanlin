use super::*;

#[test]
fn help() {
    let out = Command::new(env!("CARGO_BIN_EXE_hanlin"))
        .args(["skill", "--help"])
        .output()
        .expect("help");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    for deed in ["install", "upgrade", "status", "stage", "list", "uninstall"] {
        assert!(stdout.contains(deed), "{stdout}");
    }
}

#[test]
fn list() {
    let dir = tempdir().expect("tempdir");
    let out = Command::new(env!("CARGO_BIN_EXE_hanlin"))
        .env_remove("HANLIN_HOME")
        .args(["--home", s(dir.path()), "skill", "list"])
        .output()
        .expect("list");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("no managed skill"),
        "stdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );
}
