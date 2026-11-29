use super::mount::{MAXBYTES, MAXROWS, Response, Row, VERSION};
use crate::error::{Class, Fault, Outcome};
use std::iter::Peekable;
use std::str::Chars;

pub(super) const LINEBYTES: usize = 1024;
const SUFFIX: &str = "…[已截断]";

pub(super) struct Frame {
    pub summary: String,
    pub title: String,
    pub rows: Vec<Row>,
    pub offset: usize,
}

pub(super) struct Text<'a>(pub &'a str);

impl Text<'_> {
    pub(super) fn inline(&self) -> String {
        Scanner::new(self.0).clean()
    }

    pub(super) fn preview(&self, limit: usize) -> String {
        let clean = self.inline();
        let trimmed = clean.trim();
        if trimmed.len() <= limit {
            return trimmed.to_owned();
        }
        Text(trimmed).truncate(limit)
    }

    pub(super) fn truncate(&self, limit: usize) -> String {
        if self.0.len() <= limit {
            return self.0.to_owned();
        }
        let budget = limit.saturating_sub(SUFFIX.len());
        let mut end = 0;
        for (idx, ch) in self.0.char_indices() {
            let next = idx + ch.len_utf8();
            if next > budget {
                break;
            }
            end = next;
        }
        let mut out = self.0[..end].to_owned();
        out.push_str(SUFFIX);
        out
    }

    pub(super) fn chunks(&self, limit: usize) -> Vec<String> {
        let mut out = Vec::new();
        for part in self.0.split('\n') {
            let line = Text(part.strip_suffix('\r').unwrap_or(part)).inline();
            if line.len() <= limit {
                out.push(line);
                continue;
            }
            splitline(&line, limit, &mut out);
        }
        out
    }
}

struct Scanner<'a> {
    chars: Peekable<Chars<'a>>,
}

impl<'a> Scanner<'a> {
    fn new(raw: &'a str) -> Self {
        Self {
            chars: raw.chars().peekable(),
        }
    }

    fn clean(mut self) -> String {
        let mut out = String::new();
        while let Some(ch) = self.chars.next() {
            match ch {
                '\x1b' => self.escape(),
                '\u{009B}' => self.csi(),
                '\u{009D}' => self.osc(),
                '\u{0090}' | '\u{0098}' | '\u{009E}' | '\u{009F}' => self.string(),
                '\t' | '\r' | '\n' | '\u{2028}' | '\u{2029}' => out.push(' '),
                c if blocked(c) => {}
                c => out.push(c),
            }
        }
        out
    }

    fn escape(&mut self) {
        match self.chars.peek().copied() {
            Some('[') => {
                self.chars.next();
                self.csi();
            }
            Some(']') => {
                self.chars.next();
                self.osc();
            }
            Some('P' | 'X' | '^' | '_') => {
                self.chars.next();
                self.string();
            }
            Some(c) if ('\x20'..='\x2F').contains(&c) => {
                while self
                    .chars
                    .next_if(|next| ('\x20'..='\x2F').contains(next))
                    .is_some()
                {}
                let _ = self.chars.next_if(|next| ('\x30'..='\x7E').contains(next));
            }
            Some(c) if ('\x30'..='\x7E').contains(&c) => {
                self.chars.next();
            }
            _ => {}
        }
    }

    fn csi(&mut self) {
        while self
            .chars
            .next_if(|next| ('\x20'..='\x3F').contains(next))
            .is_some()
        {}
        let _ = self.chars.next_if(|next| ('\x40'..='\x7E').contains(next));
    }

    fn osc(&mut self) {
        while let Some(next) = self.chars.next() {
            if next == '\x07' || next == '\u{009C}' {
                break;
            }
            if next == '\x1b' && self.chars.peek() == Some(&'\\') {
                self.chars.next();
                break;
            }
        }
    }

    fn string(&mut self) {
        while let Some(next) = self.chars.next() {
            if next == '\u{009C}' {
                break;
            }
            if next == '\x1b' && self.chars.peek() == Some(&'\\') {
                self.chars.next();
                break;
            }
        }
    }
}

fn blocked(ch: char) -> bool {
    matches!(
        ch,
        '\x00'..='\x1F'
            | '\x7F'..='\u{009F}'
            | '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

fn splitline(line: &str, limit: usize, out: &mut Vec<String>) {
    let mut start = 0;
    while start < line.len() {
        let rest = &line[start..];
        let mut end = 0;
        for (idx, ch) in rest.char_indices() {
            let next = idx + ch.len_utf8();
            if next > limit && end > 0 {
                break;
            }
            end = next;
            if next >= limit {
                break;
            }
        }
        out.push(rest[..end].to_owned());
        start += end;
    }
}

pub(super) fn paginate(frame: Frame, nextfn: impl Fn(usize) -> String) -> Outcome<Response> {
    if frame.offset > 0 && frame.offset >= frame.rows.len() {
        return Err(Fault::new(Class::Input, "cursor out of range"));
    }
    let total = frame.rows.len();
    let end = (frame.offset + MAXROWS).min(total);
    let rows = if frame.offset < total {
        frame.rows[frame.offset..end].to_vec()
    } else {
        Vec::new()
    };
    let next = (frame.offset + rows.len() < total).then(|| nextfn(frame.offset + rows.len()));
    let summary = Text(&frame.summary).inline();
    let title = Text(&frame.title).inline();
    let mut resp = Response {
        version: VERSION,
        summary: Text(&summary).truncate(256),
        title: Text(&title).truncate(256),
        rows,
        next,
    };
    fit(&mut resp, frame.offset, total, &nextfn)?;
    Ok(resp)
}

fn fit(
    resp: &mut Response,
    offset: usize,
    total: usize,
    nextfn: &impl Fn(usize) -> String,
) -> Outcome<()> {
    while encodedsize(resp)? > MAXBYTES {
        if resp.rows.len() > 1 {
            resp.rows.pop();
            let cursor = offset + resp.rows.len();
            resp.next = (cursor < total).then(|| nextfn(cursor));
            continue;
        }
        if let Some(first) = resp.rows.first_mut() {
            let cur = first.text.len();
            if cur <= SUFFIX.len() {
                return Err(Fault::new(Class::State, "mount response exceeds 64 KiB"));
            }
            let target = (cur / 2).max(SUFFIX.len());
            first.text = Text(&first.text).truncate(target);
            continue;
        }
        return Err(Fault::new(Class::State, "mount response exceeds 64 KiB"));
    }
    Ok(())
}

fn encodedsize(resp: &Response) -> Outcome<usize> {
    let raw =
        serde_json::to_string(resp).map_err(|err| Fault::new(Class::State, err.to_string()))?;
    Ok(raw.len() + 1)
}
