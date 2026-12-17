mod fraction;

use crate::parse::render;
use fraction::Balance;
use hanlin::error::{Class, Fault, Outcome};
use hanlin::view::instant;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;
use std::collections::BTreeSet;
use std::io::{self, IsTerminal, Read};
use std::time::{SystemTime, UNIX_EPOCH};

const LIMIT: usize = 1024 * 1024;

#[derive(Deserialize)]
struct Envelope {
    status: String,
    command: Command,
}

#[derive(Deserialize)]
struct Command {
    name: String,
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    groups: Vec<Group>,
}

#[derive(Deserialize, Serialize)]
struct Group {
    name: String,
    buckets: Vec<Bucket>,
}

#[derive(Deserialize, Serialize)]
struct Bucket {
    window: String,
    #[serde(default, rename = "remaining_fraction")]
    fraction: Box<RawValue>,
    #[serde(default, rename = "reset_time")]
    reset: Value,
    #[serde(skip_deserializing)]
    status: &'static str,
}

#[derive(Serialize)]
struct Report {
    account: String,
    #[serde(rename = "read_at_ms")]
    read: u64,
    groups: Vec<Group>,
}

fn invalid(message: &str) -> Fault {
    Fault::new(Class::Input, message)
}

fn label(value: &str) -> bool {
    !value.is_empty() && value.trim() == value && !value.chars().any(char::is_control)
}

pub fn run(account: String, json: bool) -> Outcome<String> {
    if !label(&account) {
        return Err(invalid("invalid account alias"));
    }
    let stdin = io::stdin();
    if stdin.is_terminal() {
        return Err(invalid("pipe agy usage --json into quota"));
    }
    let mut bytes = Vec::new();
    stdin
        .lock()
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid("cannot read quota input"))?;
    if bytes.len() > LIMIT {
        return Err(invalid("quota input exceeds 1 MiB"));
    }
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Err(invalid("empty quota input"));
    }
    let read = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Fault::new(Class::State, "invalid system clock"))?
        .as_millis() as u64;
    let report = Report {
        account,
        read,
        groups: groups(&bytes, read)?,
    };
    if json {
        render(&report, true)
    } else {
        Ok(report.text())
    }
}

fn groups(bytes: &[u8], read: u64) -> Outcome<Vec<Group>> {
    let envelope: Envelope =
        serde_json::from_slice(bytes).map_err(|_| invalid("invalid AGY usage envelope"))?;
    if !envelope.status.eq_ignore_ascii_case("success") || envelope.command.name != "usage" {
        return Err(invalid("expected a successful AGY usage command"));
    }
    let mut groups = envelope.command.data.groups;
    if groups.is_empty() {
        return Err(invalid("missing quota groups"));
    }
    let mut names = BTreeSet::new();
    for group in &mut groups {
        if !label(&group.name) || !names.insert(&group.name) || group.buckets.is_empty() {
            return Err(invalid("invalid, duplicate or empty quota group"));
        }
        let mut windows = BTreeSet::new();
        let mut conflicts = BTreeSet::new();
        for bucket in &group.buckets {
            if !label(&bucket.window) {
                return Err(invalid("invalid quota window"));
            }
            if !windows.insert(&bucket.window) {
                conflicts.insert(bucket.window.clone());
            }
        }
        for bucket in &mut group.buckets {
            bucket.check(read, conflicts.contains(&bucket.window));
        }
    }
    Ok(groups)
}

impl Bucket {
    fn check(&mut self, read: u64, conflict: bool) {
        let deadline = self.reset.as_str().and_then(reset);
        let missing = self.reset.is_null();
        if deadline.is_none() {
            self.reset = Value::Null;
        }
        self.status = match (fraction::classify(&self.fraction), deadline) {
            _ if conflict => "conflict",
            (Balance::Missing, _) => "missing_fraction",
            (Balance::Invalid, _) => "invalid_fraction",
            (Balance::Outside, _) => "out_of_range",
            (_, None) if missing => "missing_reset",
            (_, None) => "invalid_reset",
            (_, Some(at)) if at <= read => "expired",
            (Balance::Zero, _) => "exhausted",
            (Balance::Positive, _) => "available",
        };
        if !matches!(self.status, "available" | "exhausted") {
            self.fraction = Box::default();
        }
    }
}

fn reset(raw: &str) -> Option<u64> {
    if !raw.is_ascii() {
        return None;
    }
    let (local, offset) = if let Some(local) = raw.strip_suffix('Z') {
        (local, 0)
    } else {
        let (local, zone) = raw.split_at_checked(raw.len().checked_sub(6)?)?;
        (local, shift(zone)?)
    };
    let core = local.get(..19)?;
    for (byte, expected) in core.bytes().zip(b"0000-00-00T00:00:00") {
        if !matches!(*expected, b'0' if byte.is_ascii_digit()) && byte != *expected {
            return None;
        }
    }
    if core.as_bytes()[17] > b'5' {
        return None;
    }
    if local.len() > 19 {
        let digits = local[19..].strip_prefix('.')?;
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
    }
    let year = core[..4].parse::<u32>().ok()?;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let limit = match &core[5..7] {
        "02" => 28 + u32::from(leap),
        "04" | "06" | "09" | "11" => 30,
        _ => 31,
    };
    if core[8..10].parse::<u32>().ok()? > limit {
        return None;
    }
    instant(&format!("{local}Z"))
        .ok()?
        .checked_add_signed(-offset)
}

fn shift(zone: &str) -> Option<i64> {
    let sign = match zone.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    if &zone[3..4] != ":"
        || !zone[1..3]
            .bytes()
            .chain(zone[4..].bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let hours = zone[1..3].parse::<i64>().ok()?;
    let minutes = zone[4..].parse::<i64>().ok()?;
    (hours < 24 && minutes < 60).then_some(sign * (hours * 60 + minutes) * 60000)
}

impl Report {
    fn text(&self) -> String {
        let mut lines = vec![format!(
            "account={:?} read_at_ms={}",
            self.account, self.read
        )];
        for group in &self.groups {
            lines.push(format!("group={:?}", group.name));
            for bucket in &group.buckets {
                lines.push(format!(
                    "  window={:?} remaining_fraction={} reset_time={} status={}",
                    bucket.window, bucket.fraction, bucket.reset, bucket.status
                ));
            }
        }
        lines.join("\n")
    }
}
