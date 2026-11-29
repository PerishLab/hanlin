use hanlin::error::{Class, Fault, Outcome};
use hanlin::mount::{MAXBYTES, Request};
use hanlin::store::Store;
use std::io::{self, Read};
use std::path::Path;

pub fn read(home: &Path) -> Outcome<String> {
    let mut raw = Vec::new();
    let limit = (MAXBYTES as u64) + 1;
    io::stdin()
        .take(limit)
        .read_to_end(&mut raw)
        .map_err(|err| Fault::new(Class::Input, format!("read mount request: {err}")))?;
    if raw.len() > MAXBYTES {
        return Err(Fault::new(Class::Input, "mount request exceeds 64 KiB"));
    }
    let text = String::from_utf8(raw)
        .map_err(|err| Fault::new(Class::Input, format!("mount request must be UTF-8: {err}")))?;
    if text.trim().is_empty() {
        return Err(Fault::new(Class::Input, "mount request is empty"));
    }
    let req: Request = serde_json::from_str(&text)
        .map_err(|err| Fault::new(Class::Input, format!("invalid mount request: {err}")))?;
    let resp = Store::query(home, |store| store.mount(&req))?;
    let body = serde_json::to_string(&resp)
        .map_err(|err| Fault::new(Class::State, format!("encode mount response: {err}")))?;
    if body.len() + 1 > MAXBYTES {
        return Err(Fault::new(Class::State, "mount response exceeds 64 KiB"));
    }
    Ok(body)
}
