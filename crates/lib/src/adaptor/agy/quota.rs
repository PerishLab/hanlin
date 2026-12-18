use super::Exhaustion;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use tempfile::NamedTempFile;

const CAP: u64 = 64 * 1024;
const ERROR: &str = "agent executor error: generating and executing: transport error (ResourceExhausted, HTTP 429): ";
const CAUSE: &str = ": RESOURCE_EXHAUSTED (code 429): ";
const INDIVIDUAL: &str = "Individual quota reached.";

pub(super) struct Log {
    file: NamedTempFile,
    from: Option<u64>,
}

impl Log {
    pub(super) fn new() -> Option<Self> {
        Some(Self {
            file: tempfile::Builder::new()
                .prefix("hanlin-agy-")
                .tempfile()
                .ok()?,
            from: None,
        })
    }

    pub(super) fn path(&self) -> &Path {
        self.file.path()
    }

    pub(super) fn begin(&mut self, overlapping: bool) {
        self.from = if overlapping {
            None
        } else {
            self.file.as_file().metadata().ok().map(|m| m.len())
        };
    }

    pub(super) fn read(&mut self) -> Option<Option<Exhaustion>> {
        let file = self.file.as_file_mut();
        file.seek(SeekFrom::Start(self.from.take()?)).ok()?;
        let mut log = String::new();
        file.take(CAP + 1).read_to_string(&mut log).ok()?;
        if log.len() as u64 > CAP {
            return None;
        }
        if log.is_empty() {
            return Some(None);
        }
        let (complete, tail) = log.split_at(log.rfind('\n')? + 1);
        let mut notices = complete.lines().filter_map(notice);
        let Some(first) = notices.next() else {
            return tail.is_empty().then_some(None);
        };
        let delay = if notices.all(|other| other == first) {
            first
        } else {
            None
        };
        Some(Some(Exhaustion { delay }))
    }
}

fn notice(line: &str) -> Option<Option<u64>> {
    let (header, message) = line.split_once("] ")?;
    let (source, _) = header.split_ascii_whitespace().last()?.split_once(':')?;
    if !header.starts_with('E') || source != "errorreport.go" {
        return None;
    }
    let (report, cause) = message.strip_prefix(ERROR)?.split_once(CAUSE)?;
    let report = report.strip_prefix(INDIVIDUAL)?;
    let cause = cause.strip_prefix(INDIVIDUAL)?;
    Some((report == cause).then(|| reset(report)).flatten())
}

fn reset(message: &str) -> Option<u64> {
    let (_, duration) = message.split_once(" Resets in ")?;
    let duration = duration.strip_suffix('.')?;
    if duration.is_empty() {
        return None;
    }
    let mut seconds = 0u64;
    let mut previous = u64::MAX;
    for field in duration.split_inclusive(['h', 'm', 's']) {
        let scale = match field.as_bytes().last()? {
            b'h' => 3600,
            b'm' => 60,
            b's' => 1,
            _ => return None,
        };
        let digits = &field[..field.len() - 1];
        if scale >= previous || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        previous = scale;
        seconds = seconds.checked_add(digits.parse::<u64>().ok()?.checked_mul(scale)?)?;
    }
    seconds.checked_mul(1000)
}
