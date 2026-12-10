use std::path::Path;
use std::process::Command;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Snapshot {
    pub branch: String,
    pub head: String,
    pub staged: usize,
    pub unstaged: usize,
    pub untracked: usize,
}

impl Snapshot {
    pub(super) fn summary(&self) -> String {
        format!(
            "branch `{}`, HEAD `{}`, staged {}, unstaged {}, untracked {}",
            self.branch, self.head, self.staged, self.unstaged, self.untracked
        )
    }
}

pub(super) fn snapshot(cwd: &Path) -> Option<Snapshot> {
    if !cwd.is_dir() {
        return None;
    }
    let output = Command::new("git")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .arg("-C")
        .arg(cwd)
        .arg("--no-optional-locks")
        .args(["status", "--porcelain=v2", "--branch", "-z"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse(&output.stdout)
}

fn parse(stdout: &[u8]) -> Option<Snapshot> {
    let mut branch = None;
    let mut head = None;
    let mut staged = 0usize;
    let mut unstaged = 0usize;
    let mut untracked = 0usize;
    let mut entries = stdout.split(|&b| b == 0);
    while let Some(raw) = entries.next() {
        if raw.is_empty() {
            continue;
        }
        let line = String::from_utf8_lossy(raw);
        if let Some(rest) = line.strip_prefix("# branch.head ") {
            branch = Some(rest.to_owned());
        } else if let Some(rest) = line.strip_prefix("# branch.oid ") {
            head = Some(shorten(rest));
        } else if line.starts_with("1 ") || line.starts_with("2 ") || line.starts_with("u ") {
            let (s, u) = xy(&line);
            staged += s;
            unstaged += u;
            if line.starts_with("2 ") {
                let _ = entries.next();
            }
        } else if line.starts_with("? ") {
            untracked += 1;
        }
    }
    Some(Snapshot {
        branch: branch?,
        head: head?,
        staged,
        unstaged,
        untracked,
    })
}

fn xy(line: &str) -> (usize, usize) {
    let bytes = line.as_bytes();
    if bytes.len() < 4 {
        return (0, 0);
    }
    let staged = usize::from(bytes[2] != b'.');
    let unstaged = usize::from(bytes[3] != b'.');
    (staged, unstaged)
}

fn shorten(oid: &str) -> String {
    if oid == "(initial)" {
        oid.to_owned()
    } else {
        oid.chars().take(12).collect()
    }
}
