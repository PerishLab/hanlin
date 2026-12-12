use crate::error::{Class, Fault, Outcome};
use crate::view::hash::digest256;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

pub(super) fn seal(cwd: &Path) -> Outcome<String> {
    fingerprint(cwd).map_err(|err| {
        Fault::new(
            Class::Conflict,
            format!(
                "cannot verify worktree {}: {err}; restore access and preview again",
                cwd.display()
            ),
        )
    })
}

fn fingerprint(cwd: &Path) -> io::Result<String> {
    let cwd = cwd.canonicalize()?;
    let metadata = cwd.metadata()?;
    if !metadata.is_dir() {
        return Err(io::Error::other("working directory is not a directory"));
    }
    let mut parts = Vec::new();
    append(&mut parts, cwd.as_os_str().as_encoded_bytes());
    if let Ok(created) = metadata.created() {
        append(&mut parts, format!("{created:?}").as_bytes());
    }
    let lookup = git(&cwd, &["rev-parse", "--show-toplevel"])?;
    if lookup.status.success() {
        let root = lookup.stdout.strip_suffix(b"\n").unwrap_or(&lookup.stdout);
        let root = path(root.strip_suffix(b"\r").unwrap_or(root))?;
        let status = checked(git(
            &root,
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "--untracked-files=all",
                "--ignore-submodules=none",
                "-z",
            ],
        )?)?;
        append(&mut parts, &status);
        let dirty = checked(git(
            &root,
            &[
                "ls-files",
                "--modified",
                "--others",
                "--exclude-standard",
                "-z",
            ],
        )?)?;
        for name in dirty.split(|b| *b == 0).filter(|name| !name.is_empty()) {
            append(&mut parts, name);
            let file = root.join(path(name)?);
            match file.symlink_metadata() {
                Ok(_) => contents(&file, &mut parts)?,
                Err(err) if err.kind() == ErrorKind::NotFound => append(&mut parts, b"missing"),
                Err(err) => return Err(err),
            }
        }
    } else if String::from_utf8_lossy(&lookup.stderr).contains("not a git repository") {
        contents(&cwd, &mut parts)?;
    } else {
        checked(lookup)?;
    }
    Ok(digest256(&parts))
}

fn git(cwd: &Path, args: &[&str]) -> io::Result<Output> {
    Command::new("git")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .env("LC_ALL", "C")
        .current_dir(cwd)
        .arg("--no-optional-locks")
        .args(["-c", "core.fsmonitor=false"])
        .args(args)
        .output()
}

fn checked(output: Output) -> io::Result<Vec<u8>> {
    if output.status.success() {
        return Ok(output.stdout);
    }
    Err(io::Error::other(
        String::from_utf8_lossy(&output.stderr).trim(),
    ))
}

#[cfg(unix)]
fn path(bytes: &[u8]) -> io::Result<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    Ok(std::ffi::OsStr::from_bytes(bytes).into())
}

#[cfg(not(unix))]
fn path(bytes: &[u8]) -> io::Result<PathBuf> {
    std::str::from_utf8(bytes)
        .map(PathBuf::from)
        .map_err(io::Error::other)
}

fn contents(path: &Path, parts: &mut Vec<u8>) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    if meta.is_dir() {
        append(parts, b"directory");
        let mut entries = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            append(parts, entry.file_name().as_encoded_bytes());
            contents(&entry.path(), parts)?;
        }
        append(parts, b"end directory");
    } else if meta.is_symlink() {
        append(parts, b"symlink");
        append(parts, path.read_link()?.as_os_str().as_encoded_bytes());
    } else if meta.is_file() {
        append(parts, b"file");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            append(parts, &meta.permissions().mode().to_le_bytes());
        }
        append(parts, &meta.len().to_le_bytes());
        let mut file = File::open(path)?;
        let mut buffer = [0; 64 * 1024];
        loop {
            let size = file.read(&mut buffer)?;
            if size == 0 {
                break;
            }
            append(parts, digest256(&buffer[..size]).as_bytes());
        }
        append(parts, b"end file");
    } else {
        return Err(io::Error::other("unsupported workspace file type"));
    }
    Ok(())
}

fn append(parts: &mut Vec<u8>, bytes: &[u8]) {
    parts.extend_from_slice(&bytes.len().to_le_bytes());
    parts.extend_from_slice(bytes);
}
