use crate::model::Vendor;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn ProcessIdToSessionId(process: u32, session: *mut u32) -> i32;
}

#[cfg(windows)]
pub(crate) fn current() -> Option<u32> {
    let mut id = 0u32;
    let ok = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut id) };
    (ok != 0).then_some(id)
}

#[cfg(not(windows))]
pub(crate) fn current() -> Option<u32> {
    None
}

pub fn isolated(vendor: Vendor, session: Option<u32>) -> Option<String> {
    if vendor == Vendor::Agy && session == Some(0) {
        return Some(
            "host process is running in isolated Windows Session 0 and cannot access interactive desktop (Session 1) Windows Credential Manager; start hanlin from an interactive desktop session such as a Bagua workspace".to_owned(),
        );
    }
    None
}

pub fn annotate(vendor: Vendor, session: Option<u32>, detail: String) -> String {
    match isolated(vendor, session) {
        Some(hint) if !detail.contains("Session 0") => format!("{detail}; {hint}"),
        _ => detail,
    }
}

pub(crate) fn enrich(vendor: Vendor, detail: String) -> String {
    annotate(vendor, current(), detail)
}

#[cfg(test)]
mod tests {
    use super::{annotate, isolated};
    use crate::model::Vendor;

    #[test]
    fn isolation() {
        let hint = isolated(Vendor::Agy, Some(0)).expect("session 0 hint");
        assert!(hint.contains("Session 0"));
        assert!(hint.contains("Session 1"));
        assert!(hint.contains("Windows Credential Manager"));
        assert!(hint.contains("Bagua"));
        assert!(isolated(Vendor::Agy, Some(1)).is_none());
        assert!(isolated(Vendor::Agy, None).is_none());
        assert!(isolated(Vendor::Codex, Some(0)).is_none());
        assert!(isolated(Vendor::Grok, Some(0)).is_none());
    }

    #[test]
    fn appended() {
        let msg = annotate(Vendor::Agy, Some(0), "auth failed".to_owned());
        assert!(msg.starts_with("auth failed; "));
        assert!(msg.contains("Session 0"));
        let once = annotate(Vendor::Agy, Some(0), msg.clone());
        assert_eq!(once, msg);
    }
}
