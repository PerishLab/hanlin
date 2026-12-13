use super::{Level, home, level};
use crate::action::Team;
use crate::command::{Cli, Command};
use clap::Parser;
use hanlin::model::Tier;
use std::path::PathBuf;

#[test]
fn verifier() {
    let args = [
        "hanlin",
        "commission",
        "--formation",
        "f",
        "--goal",
        "g",
        "--cwd",
        ".",
        "--template",
        "craft",
        "--summary",
        "s",
        "--tier",
        "leader",
    ];
    for (flags, expected) in [
        (vec!["--verify"], None),
        (
            vec!["--verify", "--verifier-tier", "light"],
            Some(Tier::Light),
        ),
    ] {
        let cli = Cli::try_parse_from(args.into_iter().chain(flags)).expect("parse");
        let Some(Command::Commission {
            tier: Level::Leader,
            verification,
            ..
        }) = cli.command
        else {
            panic!("expected commission with leader tier");
        };
        assert_eq!(verification.level.map(level), expected);
    }
    let err = Cli::try_parse_from(args.into_iter().chain(["--verifier-tier", "light"]));
    assert!(matches!(err, Err(e) if e.to_string().contains("--verify")));
}

#[test]
fn formation() {
    let args = [
        "hanlin",
        "formation",
        "create",
        "--id",
        "f",
        "--goal",
        "g",
        "--seat",
        "a:author",
    ];
    for flag in [None, Some("--verify-default")] {
        let cli = Cli::try_parse_from(args.into_iter().chain(flag)).expect("parse");
        let Some(Command::Formation {
            action: Team::Create { default, .. },
        }) = cli.command
        else {
            panic!("expected formation creation");
        };
        assert_eq!(default, flag.is_some());
    }
    assert!(Cli::try_parse_from(args.into_iter().chain(["--default"])).is_err());
}

#[test]
fn explicit() {
    let dir = PathBuf::from("custom");
    assert_eq!(home(Some(dir.clone())).expect("explicit"), dir);
}

#[test]
fn defaults() {
    let dir = plumb::config::data("hanlin").expect("data");
    let leaf = if cfg!(windows) { "hanlin" } else { ".hanlin" };
    assert_eq!(dir.file_name().and_then(|s| s.to_str()), Some(leaf));
}

#[cfg(windows)]
#[test]
fn plain() {
    use crate::process::normalize;
    assert_eq!(
        normalize(PathBuf::from(r"\\?\C:\work\hanlin")),
        PathBuf::from(r"C:\work\hanlin")
    );
    assert_eq!(
        normalize(PathBuf::from(r"\\?\UNC\srv\share\hanlin")),
        PathBuf::from(r"\\srv\share\hanlin")
    );
}
