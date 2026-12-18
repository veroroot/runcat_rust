//! 시간 도우미 (외부 크레이트 없이 RFC 3339 파싱).

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// 그레고리력 날짜 → 1970-01-01 기준 일수 (Howard Hinnant 의 days_from_civil).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// "2025-12-18T05:00:00.123+09:00" / "...Z" → unix 초.
/// 숫자만 있으면 epoch 로 보고, 10^11 이상이면 밀리초로 간주한다.
pub fn parse_timestamp(s: &str) -> Option<i64> {
    let s = s.trim();
    if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
        let n: i64 = s.parse().ok()?;
        return Some(if n >= 100_000_000_000 { n / 1000 } else { n });
    }
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, sec) = (num(11..13)?, num(14..16)?, num(17..19)?);

    // 소수점 초 건너뛰기
    let mut i = 19;
    if b.get(i) == Some(&b'.') {
        i += 1;
        while b.get(i).is_some_and(|c| c.is_ascii_digit()) {
            i += 1;
        }
    }
    let offset = match b.get(i) {
        None | Some(b'Z') | Some(b'z') => 0,
        Some(&sign @ (b'+' | b'-')) => {
            let oh = num(i + 1..i + 3)?;
            let om = if b.get(i + 3) == Some(&b':') { num(i + 4..i + 6)? } else { num(i + 3..i + 5).unwrap_or(0) };
            let o = oh * 3600 + om * 60;
            if sign == b'+' {
                o
            } else {
                -o
            }
        }
        _ => return None,
    };
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec - offset)
}

/// 리셋까지 남은 시간: "2시간 13분 후 리셋".
pub fn reset_in(reset_at: i64) -> String {
    let secs = reset_at - now_unix();
    if secs <= 0 {
        return crate::i18n::t("곧 리셋", "resets soon").into();
    }
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    if d > 0 {
        (if crate::i18n::ko() { format!("{d}일 {h}시간 후 리셋") } else { format!("resets in {d}d {h}h") })
    } else if h > 0 {
        (if crate::i18n::ko() { format!("{h}시간 {m}분 후 리셋") } else { format!("resets in {h}h {m}m") })
    } else {
        (if crate::i18n::ko() { format!("{}분 후 리셋", m.max(1)) } else { format!("resets in {}m", m.max(1)) })
    }
}

/// 창 길이(초) → "5h", "7d" 같은 라벨.
pub fn window_label(secs: i64) -> String {
    match secs {
        s if s > 0 && s % 86_400 == 0 => format!("{}d", s / 86_400),
        s if s > 0 && s % 3600 == 0 => format!("{}h", s / 3600),
        s if s > 0 => format!("{}m", s / 60),
        _ => "-".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339() {
        assert_eq!(parse_timestamp("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_timestamp("2025-01-01T00:00:00Z"), Some(1_735_689_600));
        assert_eq!(parse_timestamp("2025-01-01T09:00:00+09:00"), Some(1_735_689_600));
        assert_eq!(parse_timestamp("2025-01-01T00:00:00.123456+00:00"), Some(1_735_689_600));
        assert_eq!(parse_timestamp("1735689600"), Some(1_735_689_600));
        assert_eq!(parse_timestamp("1735689600000"), Some(1_735_689_600));
        assert_eq!(parse_timestamp("garbage"), None);
    }

    #[test]
    fn windows() {
        assert_eq!(window_label(18_000), "5h");
        assert_eq!(window_label(604_800), "7d");
    }
}

/// 로컬 시각 표시: 오늘이면 "14:40", 다른 날이면 "12/19 09:10".
pub fn local_clock(unix: i64) -> String {
    fn local(t: i64) -> Option<libc::tm> {
        let tt: libc::time_t = t as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: tt / tm 은 유효한 지역 변수, localtime_r 은 스레드 안전.
        let ok = unsafe { !libc::localtime_r(&tt, &mut tm).is_null() };
        ok.then_some(tm)
    }
    let (Some(t), Some(today)) = (local(unix), local(now_unix())) else { return "--:--".into() };
    if (t.tm_year, t.tm_yday) == (today.tm_year, today.tm_yday) {
        format!("{:02}:{:02}", t.tm_hour, t.tm_min)
    } else {
        format!("{}/{} {:02}:{:02}", t.tm_mon + 1, t.tm_mday, t.tm_hour, t.tm_min)
    }
}
