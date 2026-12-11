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
    pub(super) fn clean(&self) -> bool {
        self.staged == 0 && self.unstaged == 0 && self.untracked == 0
    }

    pub(super) fn summary(&self) -> String {
        format!(
            "branch `{}`, HEAD `{}`, staged {}, unstaged {}, untracked {}",
            self.branch,
            shorten(&self.head),
            self.staged,
            self.unstaged,
            self.untracked
        )
    }
}

pub(super) fn diagnose(base: Option<&Snapshot>, now: Option<&Snapshot>) -> String {
    let Some(now) = now else {
        return "git=none".to_owned();
    };
    let counts = format!(
        "staged={},unstaged={},untracked={}",
        now.staged, now.unstaged, now.untracked
    );
    match base {
        Some(b) if b.head != now.head || b.branch != now.branch => {
            format!(
                "git=moved({}..{},{counts})",
                shorten(&b.head),
                shorten(&now.head)
            )
        }
        Some(b) if now.clean() && !b.clean() => format!("git=changed({counts})"),
        _ if now.clean() => format!("git=clean@{}", shorten(&now.head)),
        _ => format!("git=dirty({counts})"),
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
        .args([
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=all",
            "--ignore-submodules=none",
            "-z",
        ])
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
        if let Some(rest) = raw.strip_prefix(b"# branch.head ") {
            branch = Some(std::str::from_utf8(rest).ok()?.to_owned());
        } else if let Some(rest) = raw.strip_prefix(b"# branch.oid ") {
            head = Some(std::str::from_utf8(rest).ok()?.to_owned());
        } else if raw.starts_with(b"1 ") || raw.starts_with(b"2 ") || raw.starts_with(b"u ") {
            let (s, u) = xy(raw);
            staged += s;
            unstaged += u;
            if raw.starts_with(b"2 ") {
                let _ = entries.next();
            }
        } else if raw.starts_with(b"? ") {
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

fn xy(bytes: &[u8]) -> (usize, usize) {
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
