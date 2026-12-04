use crate::parse::render;
use hanlin::error::Outcome;
use hanlin::store::Store;
use std::path::Path;

pub fn show(home: &Path, formation: Option<String>, json: bool) -> Outcome<String> {
    let report = Store::query(home, |s| s.usage(formation.as_deref()))?;
    if json {
        render(&report, true)
    } else {
        Ok(report.render())
    }
}
