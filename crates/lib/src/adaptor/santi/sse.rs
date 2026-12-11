use serde_json::Value;
use std::io::{self, BufRead, BufReader};
use std::time::Instant;
use ureq::BodyReader;

pub struct Stream {
    reader: BufReader<BodyReader<'static>>,
    event: String,
    data: Vec<String>,
}

pub enum Frame {
    Event(String, String),
    Pulse,
    Timeout,
    Closed,
}

impl Stream {
    pub fn new(body: BodyReader<'static>) -> Self {
        Self {
            reader: BufReader::new(body),
            event: String::new(),
            data: Vec::new(),
        }
    }

    pub fn next(&mut self, due: Instant) -> Frame {
        let mut line = String::new();
        loop {
            line.clear();
            match self.reader.read_line(&mut line) {
                Ok(0) => return self.flush().unwrap_or(Frame::Closed),
                Ok(_) => {
                    if let Some(frame) = self.feed(&line) {
                        return frame;
                    }
                    if Instant::now() >= due {
                        return Frame::Pulse;
                    }
                }
                Err(err) if timed(&err) => return Frame::Timeout,
                Err(_) => return Frame::Closed,
            }
        }
    }

    fn feed(&mut self, line: &str) -> Option<Frame> {
        let text = line.trim_end_matches(['\r', '\n']);
        if text.is_empty() {
            let out = self.flush();
            if out.is_none() {
                self.event.clear();
            }
            return out;
        }
        if text.starts_with(':') {
            return Some(Frame::Pulse);
        }
        if let Some(rest) = text.strip_prefix("event:") {
            self.event = rest.trim().to_owned();
        } else if let Some(rest) = text.strip_prefix("data:") {
            self.data
                .push(rest.strip_prefix(' ').unwrap_or(rest).to_owned());
        }
        None
    }

    fn flush(&mut self) -> Option<Frame> {
        if self.data.is_empty() {
            return None;
        }
        let name = std::mem::take(&mut self.event);
        let body = std::mem::take(&mut self.data).join("\n");
        Some(Frame::Event(name, body))
    }
}

pub fn terminal(event: &str, data: &str) -> bool {
    if event != "turn" {
        return false;
    }
    let Ok(val) = serde_json::from_str::<Value>(data) else {
        return false;
    };
    let beat = val
        .pointer("/payload/beat")
        .or_else(|| val.get("beat"))
        .and_then(Value::as_str);
    matches!(beat, Some("completed" | "failed"))
}

fn timed(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    ) || err
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<ureq::Error>())
        .is_some_and(|e| matches!(e, ureq::Error::Timeout(_)))
}
