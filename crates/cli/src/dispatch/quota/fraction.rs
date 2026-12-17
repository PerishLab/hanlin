use serde_json::value::RawValue;

pub(super) enum Balance {
    Missing,
    Invalid,
    Outside,
    Zero,
    Positive,
}

pub(super) fn classify(raw: &RawValue) -> Balance {
    let token = raw.get();
    if token == "null" {
        return Balance::Missing;
    }
    let unsigned = token.strip_prefix('-').unwrap_or(token);
    if !unsigned.starts_with(|c: char| c.is_ascii_digit()) {
        return Balance::Invalid;
    }
    let (mantissa, power) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
    let point = mantissa.find('.').unwrap_or(mantissa.len());
    let mut digits = mantissa.bytes().filter(|byte| *byte != b'.');
    let Some((index, first)) = digits.by_ref().enumerate().find(|(_, byte)| *byte != b'0') else {
        return Balance::Zero;
    };
    if token.starts_with('-') {
        return Balance::Outside;
    }
    let exponent = power.parse::<i64>().unwrap_or(if power.starts_with('-') {
        i64::MIN
    } else {
        i64::MAX
    });
    let order = exponent.saturating_add(point as i64 - index as i64 - 1);
    match order {
        ..0 => Balance::Positive,
        0 if first == b'1' && digits.all(|byte| byte == b'0') => Balance::Positive,
        _ => Balance::Outside,
    }
}
