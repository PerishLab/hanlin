use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const DEFAULT: &str = "http://127.0.0.1:43307";

#[derive(Clone, Debug)]
pub struct Config {
    pub base: String,
    pub token: Option<String>,
}

#[derive(Default)]
struct Entry {
    base: Option<String>,
    token: Option<String>,
}

struct Env<'a>(&'a BTreeMap<String, String>);

impl Env<'_> {
    fn get(&self, key: &str) -> Option<String> {
        self.0
            .get(key)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }

    fn token(&self) -> Option<String> {
        if let Some(val) = self.get("SANTI_API_KEY") {
            return Some(val);
        }
        for key in ["SANTI_API_KEY_FILE", "SANTI_OPERATOR_TOKEN_FILE"] {
            if let Some(path) = self.get(key)
                && let Some(val) = read(&expand(&path, None))
            {
                return Some(val);
            }
        }
        None
    }

    fn clients(&self) -> Vec<PathBuf> {
        let mut list = Vec::new();
        if let Some(root) = self.get("SANTI_HOME").or_else(|| envvar("SANTI_HOME")) {
            list.push(PathBuf::from(root).join("client.toml"));
        }
        if let Some(dir) = data() {
            list.push(dir.join("santi").join("client.toml"));
        }
        if let Some(dir) = home() {
            list.push(dir.join(".santi").join("local").join("client.toml"));
        }
        list
    }

    fn operator(&self) -> Option<String> {
        let mut paths = Vec::new();
        if let Some(root) = self.get("SANTI_HOME").or_else(|| envvar("SANTI_HOME")) {
            paths.push(PathBuf::from(root).join("catalog-operator"));
        }
        if let Some(dir) = home() {
            paths.push(dir.join(".santi").join("local").join("catalog-operator"));
        }
        paths.into_iter().find_map(|path| read(&path))
    }
}

pub fn resolve(cwd: &Path, extra: &BTreeMap<String, String>) -> Config {
    let vars = Env(extra);
    let mut base = vars.get("SANTI_BASE_URL").map(|s| normalize(&s));
    let mut token = vars.token();
    if base.is_none() {
        base = envvar("SANTI_BASE_URL").map(|s| normalize(&s));
    }
    if token.is_none() {
        token = process();
    }
    if let Some(path) = ancestor(cwd)
        && let Some(entry) = load(&path)
    {
        apply(&mut base, &mut token, entry);
    }
    let mut found = false;
    for path in vars.clients() {
        if path.is_file() {
            found = true;
            if let Some(entry) = load(&path) {
                apply(&mut base, &mut token, entry);
            }
        }
    }
    let url = base.unwrap_or_else(|| DEFAULT.to_owned());
    if token.is_none() && !found && loopback(&url) {
        token = vars.operator();
    }
    Config { base: url, token }
}

pub fn secret(key: &str) -> bool {
    matches!(
        key.to_ascii_uppercase().as_str(),
        "SANTI_API_KEY" | "SANTI_API_KEY_FILE" | "SANTI_OPERATOR_TOKEN_FILE" | "HANLIN_DEPTH"
    )
}

pub fn loopback(url: &str) -> bool {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .unwrap_or(url);
    let authority = rest.split('/').next().unwrap_or("");
    if let Some(tail) = authority.strip_prefix("[::1]") {
        return tail.is_empty() || tail.starts_with(':');
    }
    let host = authority
        .split_once(':')
        .map_or(authority, |(left, _)| left)
        .to_ascii_lowercase();
    host == "localhost" || host == "127.0.0.1" || host.starts_with("127.")
}

fn normalize(url: &str) -> String {
    url.trim().trim_end_matches('/').to_owned()
}

fn apply(base: &mut Option<String>, token: &mut Option<String>, entry: Entry) {
    let compatible = match (base.as_deref(), entry.base.as_deref()) {
        (None, _) | (_, None) => true,
        (Some(cur), Some(cand)) => cur == cand || (loopback(cur) && loopback(cand)),
    };
    if base.is_none() {
        *base = entry.base;
    }
    if token.is_none() && compatible {
        *token = entry.token;
    }
}

fn process() -> Option<String> {
    if let Some(val) = envvar("SANTI_API_KEY") {
        return Some(val);
    }
    for key in ["SANTI_API_KEY_FILE", "SANTI_OPERATOR_TOKEN_FILE"] {
        if let Some(path) = envvar(key)
            && let Some(val) = read(&expand(&path, None))
        {
            return Some(val);
        }
    }
    None
}

fn ancestor(cwd: &Path) -> Option<PathBuf> {
    let mut cur = Some(cwd);
    while let Some(dir) = cur {
        let candidate = dir.join(".local").join("secrets").join("santi.toml");
        if candidate.is_file() {
            return Some(candidate);
        }
        if dir.join("plumb.toml").exists() || dir.join(".git").exists() {
            break;
        }
        cur = dir.parent();
    }
    None
}

fn data() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        envvar("LOCALAPPDATA").map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = envvar("XDG_DATA_HOME") {
            return Some(PathBuf::from(xdg));
        }
        home().map(|dir| dir.join(".local").join("share"))
    }
}

fn home() -> Option<PathBuf> {
    envvar("HOME")
        .or_else(|| envvar("USERPROFILE"))
        .map(PathBuf::from)
}

fn load(path: &Path) -> Option<Entry> {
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
                .and_then(|val| read(&expand(val, dir)))
        })
        .or_else(|| fields.get("operator").and_then(|val| credential(val, dir)));
    Some(Entry { base, token })
}

fn credential(value: &str, base: Option<&Path>) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = expand(trimmed, base);
    if path.is_file() {
        return read(&path);
    }
    Some(trimmed.to_owned())
}

fn expand(spec: &str, base: Option<&Path>) -> PathBuf {
    if let Some(rest) = spec.strip_prefix("~/").or_else(|| spec.strip_prefix("~\\"))
        && let Some(dir) = home()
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

fn read(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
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
            out.push(escape(ch));
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else {
            out.push(ch);
        }
    }
    out
}

fn escape(ch: char) -> char {
    match ch {
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        other => other,
    }
}

fn envvar(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}
