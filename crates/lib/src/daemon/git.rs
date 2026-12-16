use std::path::Path;
use std::process::Command;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Snapshot {
    pub branch: String,
    pub head: String,
    pub tree: Option<String>,
    pub staged: usize,
    pub unstaged: usize,
    pub untracked: usize,
}

impl Snapshot {
    pub(super) fn clean(&self) -> bool {
        self.staged == 0 && self.unstaged == 0 && self.untracked == 0
    }

    pub(super) fn summary(&self) -> String {
        let tree = match &self.tree {
            Some(oid) => format!(", tree `{oid}`"),
            None => String::new(),
        };
        format!(
            "branch `{}`, HEAD `{}`{tree}, staged {}, unstaged {}, untracked {}",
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

fn command(cwd: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .arg("-C")
        .arg(cwd)
        .arg("--no-optional-locks");
    cmd
}

pub(super) fn snapshot(cwd: &Path) -> Option<Snapshot> {
    if !cwd.is_dir() {
        return None;
    }
    let output = command(cwd)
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
    let mut item = parse(&output.stdout)?;
    item.tree = tree(cwd);
    Some(item)
}

fn tree(cwd: &Path) -> Option<String> {
    let output = command(cwd).arg("write-tree").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let oid = std::str::from_utf8(&output.stdout).ok()?.trim();
    if oid.len() == 40
        && oid
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        Some(oid.to_owned())
    } else {
        None
    }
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
        tree: None,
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn run(cwd: &Path, args: &[&str]) -> String {
        let out = command(cwd).args(args).output().expect("git");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn init(cwd: &Path) {
        run(cwd, &["init"]);
        run(cwd, &["config", "user.name", "Hanlin Test"]);
        run(cwd, &["config", "user.email", "hanlin@example.com"]);
        fs::write(cwd.join("a.txt"), "one\n").expect("write");
        run(cwd, &["add", "a.txt"]);
        run(cwd, &["commit", "-m", "init"]);
    }

    #[test]
    fn nongit() {
        let dir = tempdir().expect("dir");
        assert!(snapshot(dir.path()).is_none());
    }

    #[test]
    fn staged() {
        let dir = tempdir().expect("dir");
        init(dir.path());
        let first = snapshot(dir.path()).expect("clean");
        let oid = first.tree.clone().expect("tree");
        assert_eq!(oid.len(), 40);
        assert!(
            oid.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        assert_eq!(oid, run(dir.path(), &["write-tree"]));
        assert_eq!(first.staged, 0);
        assert_eq!(first.unstaged, 0);
        assert_eq!(first.untracked, 0);

        fs::write(dir.path().join("a.txt"), "two\n").expect("edit");
        run(dir.path(), &["add", "a.txt"]);
        let second = snapshot(dir.path()).expect("staged");
        let next = second.tree.clone().expect("next");
        assert_eq!(next.len(), 40);
        assert_eq!(next, run(dir.path(), &["write-tree"]));
        assert_eq!(second.head, first.head);
        assert_ne!(next, oid);
        assert_eq!(second.staged, 1);
        assert_eq!(second.unstaged, 0);
        assert_eq!(second.untracked, 0);
    }

    #[test]
    fn summary() {
        let oid = "4b825dc642cb6eb9a060e54bf8d69288fbee4904".to_owned();
        let some = Snapshot {
            branch: "main".to_owned(),
            head: "e2d5dbe55e6c787564e1fedac02ec483af2c0e8f".to_owned(),
            tree: Some(oid.clone()),
            staged: 0,
            unstaged: 0,
            untracked: 0,
        };
        assert_eq!(
            some.summary(),
            format!(
                "branch `main`, HEAD `e2d5dbe55e6c`, tree `{oid}`, staged 0, unstaged 0, untracked 0"
            )
        );
        let none = Snapshot { tree: None, ..some };
        assert_eq!(
            none.summary(),
            "branch `main`, HEAD `e2d5dbe55e6c`, staged 0, unstaged 0, untracked 0"
        );
    }
}
