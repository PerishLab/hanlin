use super::normalize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Entry {
    pub(super) base: Option<String>,
    pub(super) token: Option<String>,
}

pub(super) fn load(path: &Path, root: Option<&Path>) -> Option<Entry> {
    let text = fs::read_to_string(path).ok()?;
    let mut fields = BTreeMap::new();
    let mut section = String::new();
    for line in text.lines() {
        let clean = strip(line).trim();
        if clean.is_empty() {
            continue;
        }
        if let Some(head) = clean.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = head.trim().to_owned();
            continue;
        }
        if !section.is_empty() && section != "local" {
            continue;
        }
        if let Some((key, val)) = clean.split_once('=')
            && let Some(parsed) = unquote(val.trim())
        {
            fields.insert(key.trim().to_owned(), parsed);
        }
    }
    let dir = path.parent();
    let base = fields
        .get("base_url")
        .or_else(|| fields.get("endpoint"))
        .map(|s| normalize(s))
        .filter(|s| !s.is_empty());
    let token = fields
        .get("api_key")
        .or_else(|| fields.get("token"))
        .cloned()
        .or_else(|| {
            fields
                .get("api_key_file")
                .and_then(|val| read(&expand(val, dir, root)))
        })
        .or_else(|| {
            fields
                .get("operator")
                .and_then(|val| credential(val, dir, root))
        });
    Some(Entry { base, token })
}

fn credential(value: &str, base: Option<&Path>, root: Option<&Path>) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = expand(trimmed, base, root);
    if path.is_file() {
        read(&path)
    } else {
        Some(trimmed.to_owned())
    }
}

pub(super) fn expand(spec: &str, base: Option<&Path>, root: Option<&Path>) -> PathBuf {
    if let Some(rest) = spec.strip_prefix("~/").or_else(|| spec.strip_prefix("~\\"))
        && let Some(dir) = root
    {
        return dir.join(rest);
    }
    let path = PathBuf::from(spec);
    if path.is_relative()
        && let Some(dir) = base
    {
        return dir.join(path);
    }
    path
}

pub(super) fn read(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn strip(line: &str) -> &str {
    let mut quote = None;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match (quote, ch) {
            (Some('"'), '\\') => escaped = true,
            (Some(q), c) if q == c => quote = None,
            (None, '"' | '\'') => quote = Some(ch),
            (None, '#') => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn unquote(text: &str) -> Option<String> {
    if let Some(inner) = text.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return (!inner.trim().is_empty()).then(|| inner.to_owned());
    }
    if let Some(inner) = text.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let out = unescape(inner);
        return (!out.trim().is_empty()).then_some(out);
    }
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn unescape(inner: &str) -> String {
    let mut out = String::with_capacity(inner.len());
    let mut escaped = false;
    for ch in inner.chars() {
        if escaped {
            out.push(match ch {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                other => other,
            });
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else {
            out.push(ch);
        }
    }
    out
}
