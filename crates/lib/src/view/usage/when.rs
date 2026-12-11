use crate::error::{Class, Fault, Outcome};

pub fn instant(raw: &str) -> Outcome<u64> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(Fault::new(Class::Input, "empty time"));
    }
    if let Some(ms) = digits(raw) {
        return Ok(ms);
    }
    civil(raw).ok_or_else(|| Fault::new(Class::Input, format!("invalid time: {raw}")))
}

fn digits(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u64 = text.parse().ok()?;
    Some(if text.len() == 10 {
        n.saturating_mul(1000)
    } else {
        n
    })
}

fn civil(stamp: &str) -> Option<u64> {
    let (date, rest) = match stamp.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (stamp, None),
    };
    let mut parts = date.split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    if !(1..=12).contains(&m) || d == 0 || d > 31 {
        return None;
    }
    let clock = match rest {
        None => Clock {
            h: 0,
            min: 0,
            s: 0,
            ms: 0,
        },
        Some(t) => clock(t)?,
    };
    join(Stamp {
        y,
        m,
        d,
        h: clock.h,
        min: clock.min,
        s: clock.s,
        ms: clock.ms,
    })
}

struct Stamp {
    y: i32,
    m: u32,
    d: u32,
    h: u32,
    min: u32,
    s: u32,
    ms: u32,
}

struct Clock {
    h: u32,
    min: u32,
    s: u32,
    ms: u32,
}

fn clock(time: &str) -> Option<Clock> {
    let body = time
        .strip_suffix('Z')
        .or_else(|| time.strip_suffix("+00:00"))?;
    let (hms, frac) = match body.split_once('.') {
        Some((hms, rest)) => (hms, Some(rest)),
        None => (body, None),
    };
    let mut parts = hms.split(':');
    let h: u32 = parts.next()?.parse().ok()?;
    let min: u32 = parts.next()?.parse().ok()?;
    let s: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    if h > 23 || min > 59 || s > 60 {
        return None;
    }
    Some(Clock {
        h,
        min,
        s,
        ms: fraction(frac)?,
    })
}

fn fraction(part: Option<&str>) -> Option<u32> {
    let Some(f) = part else {
        return Some(0);
    };
    if f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let take = if f.len() >= 3 { &f[..3] } else { f };
    let n: u32 = take.parse().ok()?;
    Some(match take.len() {
        1 => n.saturating_mul(100),
        2 => n.saturating_mul(10),
        _ => n,
    })
}

fn join(at: Stamp) -> Option<u64> {
    let days = days(at.y, at.m, at.d);
    let secs = days
        .checked_mul(86400)?
        .checked_add(i64::from(at.h) * 3600)?
        .checked_add(i64::from(at.min) * 60)?
        .checked_add(i64::from(at.s))?;
    let total = u64::try_from(secs)
        .ok()?
        .checked_mul(1000)?
        .checked_add(u64::from(at.ms))?;
    Some(total)
}

fn days(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = i64::from(y.div_euclid(400));
    let yoe = y.rem_euclid(400) as u32;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + i64::from(doe) - 719468
}
