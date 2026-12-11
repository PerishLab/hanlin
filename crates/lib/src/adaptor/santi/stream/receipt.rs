use crate::adaptor::Event;
use crate::adaptor::santi::http::nonempty;
use serde_json::Value;

pub(super) fn receipt(strand: &str, body: &str) -> Result<(String, Option<String>), Event> {
    let parsed: Value = serde_json::from_str(body).map_err(|err| {
        Event::Unknown(format!(
            "santi send malformed receipt json for strand {strand}: {err}"
        ))
    })?;
    let inbox = nonempty(parsed.pointer("/receipt/inbox")).ok_or_else(|| {
        Event::Unknown(format!(
            "santi send missing receipt inbox for strand {strand}"
        ))
    })?;
    if nonempty(parsed.pointer("/receipt/strand")).as_deref() != Some(strand) {
        return Err(Event::Unknown(format!(
            "santi send receipt strand mismatch for strand {strand} receipt {inbox}"
        )));
    }
    let turn = nonempty(
        parsed
            .pointer("/turn/id")
            .or_else(|| parsed.pointer("/receipt/turn")),
    );
    Ok((inbox, turn))
}
