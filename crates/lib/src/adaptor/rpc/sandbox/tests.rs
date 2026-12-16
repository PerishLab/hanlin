use super::*;
use tempfile::tempdir;

#[test]
fn restrict() {
    let abi = unsafe { syscall(CREATE, std::ptr::null::<c_void>(), 0usize, VERSION) };
    if abi <= 0 {
        return;
    }
    let dir = tempdir().expect("tempdir");
    let home = dir.path().join("home");
    let work = dir.path().join("work");
    let temp = dir.path().join("tmp");
    let ssh = home.join(".ssh");
    let vault = home.join(".runseal");
    fs::create_dir_all(&work).expect("work");
    fs::create_dir_all(&temp).expect("tmp");
    fs::create_dir_all(&ssh).expect("ssh");
    fs::create_dir_all(&vault).expect("vault");
    let key = ssh.join("id_ed25519");
    let secret = vault.join("secret");
    fs::write(&key, "private").expect("key");
    fs::write(&secret, "token").expect("secret");

    let mut vars = BTreeMap::new();
    vars.insert("HOME".to_owned(), home.to_string_lossy().into_owned());
    vars.insert("CARGO_TARGET_DIR".to_owned(), String::new());
    vars.insert("TMPDIR".to_owned(), String::new());

    let lines = [
        "import os, pathlib, sys",
        &format!("work = pathlib.Path({:?})", work.to_string_lossy()),
        "(work / 'ok.txt').write_text('yes')",
        "assert (work / 'ok.txt').read_text() == 'yes'",
        &format!(
            "tmp = pathlib.Path({:?}) / f'hl-ll-{{os.getpid()}}'",
            temp.to_string_lossy()
        ),
        "tmp.write_text('tmp')",
        "tmp.unlink()",
        "assert os.listdir('/usr')",
        &format!(
            "for target in ({:?}, {:?}):",
            key.to_string_lossy(),
            secret.to_string_lossy()
        ),
        "    try:",
        "        pathlib.Path(target).read_text()",
        "        sys.exit(10)",
        "    except PermissionError:",
        "        pass",
        "try:",
        &format!(
            "    pathlib.Path({:?}).write_text('no')",
            home.join("escaped").to_string_lossy()
        ),
        "    sys.exit(11)",
        "except PermissionError:",
        "    pass",
    ];
    let mut cmd = Command::new("python3");
    cmd.arg("-c").arg(lines.join("\n")).current_dir(&work);
    let roots = [temp.as_path(), Path::new("/dev")];
    scoped(&mut cmd, &work, &vars, &roots);
    let out = cmd.output().expect("spawn");
    assert!(
        out.status.success(),
        "status={:?} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn worktree() {
    let dir = tempdir().expect("tempdir");
    let repo = dir.path().join("repo").join(".git");
    let wt = repo.join("worktrees").join("slot");
    let work = dir.path().join("member");
    fs::create_dir_all(&wt).expect("wt");
    fs::create_dir_all(&work).expect("work");
    fs::write(wt.join("commondir"), "../..\n").expect("commondir");
    fs::write(work.join(".git"), format!("gitdir: {}\n", wt.display())).expect("gitfile");
    let dirs = gitdirs(&work);
    let canon = fs::canonicalize(&repo).expect("canon");
    assert!(dirs.contains(&canon), "{dirs:?}");
}
