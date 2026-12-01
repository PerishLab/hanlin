use plumb::skill::Kit;
use plumb::skill::command::{Command, Deed};
use std::path::PathBuf;

const RELEASES: &str = "https://releases.hanlin.perish.uk";
const DEPOT: &str = "https://depot.hanlin.perish.uk";

pub fn run(home: Option<PathBuf>, action: Deed) -> i32 {
    let dir = match crate::parse::home(home) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("hanlin skill: {err}");
            return 1;
        }
    };
    let releases = plumb::config::value("HANLIN_RELEASES").unwrap_or_else(|| RELEASES.to_owned());
    let kit = Kit {
        name: "hanlin".to_owned(),
        home: plumb::config::home().unwrap_or_else(|| PathBuf::from(".")),
        state: dir.join("state").join("skills.json"),
        url: releases,
    };
    let depot = kit.depot(DEPOT, "hanlin", plumb::version!("HANLIN"));
    Command("hanlin").run(&depot, action)
}
