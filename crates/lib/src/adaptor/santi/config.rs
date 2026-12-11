mod parse;

use parse::{Entry, expand, load, read};
use std::collections::BTreeMap;
use std::env;
use std::path::{Path, PathBuf};

const DEFAULT: &str = "http://127.0.0.1:43307";

#[derive(Clone, Debug)]
pub struct Config {
    pub base: String,
    pub token: Option<String>,
}

pub struct Inputs<'a> {
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub home: Option<PathBuf>,
}

impl Inputs<'_> {
    pub fn resolve(&self, cwd: &Path, extra: &BTreeMap<String, String>) -> Config {
        let vars = Env(extra);
        let mut base = vars.get("SANTI_BASE_URL").map(|s| normalize(&s));
        let mut token = vars.token(self);
        if base.is_none() {
            base = lookup(self, "SANTI_BASE_URL").map(|s| normalize(&s));
        }
        if token.is_none() {
            token = process(self);
        }
        let root = self.home.as_deref();
        if let Some(path) = ancestor(cwd)
            && let Some(entry) = load(&path, root)
        {
            apply(&mut base, &mut token, entry);
        }
        let mut found = false;
        for path in vars.clients(self) {
            if path.is_file() {
                found = true;
                if let Some(entry) = load(&path, root) {
                    apply(&mut base, &mut token, entry);
                }
            }
        }
        let url = base.unwrap_or_else(|| DEFAULT.to_owned());
        if token.is_none() && !found && loopback(&url) {
            token = vars.operator(self);
        }
        Config { base: url, token }
    }
}

pub fn resolve(cwd: &Path, extra: &BTreeMap<String, String>) -> Config {
    Inputs {
        env: &envvar,
        home: home(),
    }
    .resolve(cwd, extra)
}

struct Env<'a>(&'a BTreeMap<String, String>);

impl Env<'_> {
    fn get(&self, key: &str) -> Option<String> {
        clean(self.0.get(key).cloned())
    }

    fn token(&self, inputs: &Inputs) -> Option<String> {
        if let Some(val) = self.get("SANTI_API_KEY") {
            return Some(val);
        }
        for key in ["SANTI_API_KEY_FILE", "SANTI_OPERATOR_TOKEN_FILE"] {
            if let Some(path) = self.get(key)
                && let Some(val) = read(&expand(&path, None, inputs.home.as_deref()))
            {
                return Some(val);
            }
        }
        None
    }

    fn clients(&self, inputs: &Inputs) -> Vec<PathBuf> {
        let mut list = Vec::new();
        if let Some(root) = self
            .get("SANTI_HOME")
            .or_else(|| lookup(inputs, "SANTI_HOME"))
        {
            list.push(PathBuf::from(root).join("client.toml"));
        }
        if let Some(dir) = data(inputs) {
            list.push(dir.join("santi").join("client.toml"));
        }
        if let Some(dir) = &inputs.home {
            list.push(dir.join(".santi").join("local").join("client.toml"));
        }
        list
    }

    fn operator(&self, inputs: &Inputs) -> Option<String> {
        let mut paths = Vec::new();
        if let Some(root) = self
            .get("SANTI_HOME")
            .or_else(|| lookup(inputs, "SANTI_HOME"))
        {
            paths.push(PathBuf::from(root).join("catalog-operator"));
        }
        if let Some(dir) = &inputs.home {
            paths.push(dir.join(".santi").join("local").join("catalog-operator"));
        }
        paths.into_iter().find_map(|path| read(&path))
    }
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

fn process(inputs: &Inputs) -> Option<String> {
    if let Some(val) = lookup(inputs, "SANTI_API_KEY") {
        return Some(val);
    }
    for key in ["SANTI_API_KEY_FILE", "SANTI_OPERATOR_TOKEN_FILE"] {
        if let Some(path) = lookup(inputs, key)
            && let Some(val) = read(&expand(&path, None, inputs.home.as_deref()))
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

fn data(inputs: &Inputs) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        lookup(inputs, "LOCALAPPDATA").map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        lookup(inputs, "XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                inputs
                    .home
                    .as_deref()
                    .map(|dir| dir.join(".local").join("share"))
            })
    }
}

fn home() -> Option<PathBuf> {
    envvar("HOME")
        .or_else(|| envvar("USERPROFILE"))
        .map(PathBuf::from)
}

fn envvar(key: &str) -> Option<String> {
    clean(env::var(key).ok())
}

fn lookup(inputs: &Inputs, key: &str) -> Option<String> {
    clean((inputs.env)(key))
}

fn clean(val: Option<String>) -> Option<String> {
    val.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}
