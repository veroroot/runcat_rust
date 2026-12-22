//! Cursor 사용량: 이번 결제 주기의 플랜 사용률과 금액.
//!
//! 토큰 위치: ~/Library/Application Support/Cursor/User/globalStorage/state.vscdb
//!   (Windows: %APPDATA%\Cursor\User\globalStorage\state.vscdb)
//!   (SQLite, ItemTable 의 key = 'cursorAuth/accessToken', 값은 JWT)
//! API: GET https://cursor.com/api/usage-summary
//!   Cookie: WorkosCursorSessionToken=<userId>%3A%3A<jwt>   (userId = JWT sub 의 '|' 뒤 부분)
//!   { "membershipType", "billingCycleEnd", "isUnlimited",
//!     "individualUsage": { "plan": {"used","limit","totalPercentUsed"}, "onDemand": {"enabled","used","limit"} } }
//!   금액 단위는 센트.

use std::path::PathBuf;
#[cfg(not(windows))]
use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use super::http::{get_json, num};
use super::time::{now_unix, parse_timestamp};
#[cfg(not(windows))]
use super::run_command;
use super::{FetchError, FetchResult, Provider};
use crate::state::{ProviderUsage, UsageBar};

const USAGE_URL: &str = "https://cursor.com/api/usage-summary";

pub struct Cursor;

#[cfg(not(windows))]
fn db_path() -> Option<PathBuf> {
    Some(super::home_dir()?.join("Library/Application Support/Cursor/User/globalStorage/state.vscdb"))
}

/// %APPDATA%\Cursor\User\globalStorage\state.vscdb
#[cfg(windows)]
fn db_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Cursor\\User\\globalStorage\\state.vscdb"))
}

const TOKEN_QUERY: &str = "SELECT value FROM ItemTable WHERE key = 'cursorAuth/accessToken' LIMIT 1;";

/// Windows 에는 sqlite3 명령이 없으므로 내장 SQLite(rusqlite)로 읽기 전용 조회.
#[cfg(windows)]
fn read_token() -> Result<String, FetchError> {
    use rusqlite::{Connection, OpenFlags};
    let db = db_path().filter(|p| p.exists()).ok_or(FetchError::NotConfigured)?;
    let failed = || FetchError::Transient(crate::i18n::t("Cursor DB 읽기 실패", "Cursor DB read failed").into());
    let conn = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|_| failed())?;
    let _ = conn.busy_timeout(Duration::from_secs(5));
    // 값이 TEXT 또는 BLOB 으로 저장되어 있을 수 있다.
    let read = |row: &rusqlite::Row<'_>| -> rusqlite::Result<String> {
        Ok(match row.get_ref(0)? {
            rusqlite::types::ValueRef::Text(b) | rusqlite::types::ValueRef::Blob(b) => String::from_utf8_lossy(b).into_owned(),
            _ => String::new(),
        })
    };
    let value: Option<String> = match conn.query_row(TOKEN_QUERY, [], read) {
        Ok(v) => Some(v),
        Err(rusqlite::Error::QueryReturnedNoRows) => None,
        Err(_) => return Err(failed()),
    };
    parse_token(&value.unwrap_or_default())
}

fn parse_token(raw: &str) -> Result<String, FetchError> {
    let token = raw.trim().trim_matches('"').to_string();
    if token.split('.').count() < 3 {
        return Err(FetchError::NotConfigured); // 로그아웃 상태
    }
    Ok(token)
}

/// macOS 기본 sqlite3 로 읽기 전용 조회 (Cursor 가 실행 중이어도 안전).
#[cfg(not(windows))]
fn read_token() -> Result<String, FetchError> {
    let db = db_path().filter(|p| p.exists()).ok_or(FetchError::NotConfigured)?;
    let out = run_command(
        Command::new("/usr/bin/sqlite3")
            .arg("-readonly")
            // Cursor 가 쓰는 중이면(깨어난 직후 토큰 갱신 등) 바로 실패하지 말고 잠시 기다린다
            .args(["-cmd", ".timeout 3000"])
            .arg(&db)
            .arg(TOKEN_QUERY),
        Duration::from_secs(5),
    )
    .ok_or_else(|| FetchError::Transient(crate::i18n::t("Cursor DB 읽기 시간 초과", "Cursor DB read timed out").into()))?;
    if !out.status.success() {
        return Err(FetchError::Transient(crate::i18n::t("Cursor DB 읽기 실패", "Cursor DB read failed").into()));
    }
    parse_token(&String::from_utf8_lossy(&out.stdout))
}

fn base64url_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut buf, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => return None,
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn jwt_payload(token: &str) -> Option<Value> {
    let payload = token.split('.').nth(1)?;
    serde_json::from_slice(&base64url_decode(payload)?).ok()
}

fn dollars(cents: f64) -> String {
    format!("${:.2}", cents / 100.0)
}

fn usage(v: &Value) -> ProviderUsage {
    let mut bars = Vec::new();
    let mut notes = Vec::new();
    let reset_at = v.get("billingCycleEnd").and_then(Value::as_str).and_then(parse_timestamp);
    let indiv = v.get("individualUsage");

    if let Some(plan) = indiv.and_then(|i| i.get("plan")) {
        let used = num(plan.get("used"));
        let limit = num(plan.get("limit")).filter(|l| *l > 0.0);
        let pct = num(plan.get("totalPercentUsed")).or_else(|| Some(used? / limit? * 100.0));
        if let Some(pct) = pct {
            let extra = used.zip(limit).map(|(u, l)| format!("{} / {}", dollars(u), dollars(l)));
            bars.push(UsageBar { label: "Plan".into(), pct, reset_at, extra });
        }
    }
    if let Some(od) = indiv.and_then(|i| i.get("onDemand")).filter(|o| o.get("enabled").and_then(Value::as_bool) == Some(true)) {
        let used = num(od.get("used")).unwrap_or(0.0);
        match num(od.get("limit")).filter(|l| *l > 0.0) {
            Some(limit) => bars.push(UsageBar {
                label: "On-demand".into(),
                pct: used / limit * 100.0,
                reset_at: None,
                extra: Some(format!("{} / {}", dollars(used), dollars(limit))),
            }),
            None if used > 0.0 => notes.push(crate::tr!("On-demand 사용 {}", "On-demand used {}", dollars(used))),
            None => {}
        }
    }
    if v.get("isUnlimited").and_then(Value::as_bool) == Some(true) {
        notes.push(crate::i18n::t("무제한 플랜", "Unlimited plan").into());
    }
    let plan = v.get("membershipType").and_then(Value::as_str).filter(|s| !s.is_empty()).map(|s| {
        s.split('_').map(|w| w.chars().take(1).flat_map(char::to_uppercase).chain(w.chars().skip(1)).collect::<String>()).collect::<Vec<_>>().join(" ")
    });
    ProviderUsage { plan, bars, notes, ..Default::default() }
}

impl Provider for Cursor {
    fn fetch(&mut self) -> FetchResult {
        let token = read_token()?;
        let payload = jwt_payload(&token).ok_or(FetchError::NotConfigured)?;
        if num(payload.get("exp")).is_some_and(|exp| (exp as i64) <= now_unix()) {
            return Err(FetchError::Expired(crate::i18n::t("토큰 만료 — Cursor 를 실행하면 갱신됩니다", "Token expired — open Cursor to refresh").into()));
        }
        let sub = payload.get("sub").and_then(Value::as_str).ok_or(FetchError::NotConfigured)?;
        let user_id = sub.rsplit('|').next().unwrap_or(sub);
        let cookie = format!("WorkosCursorSessionToken={user_id}%3A%3A{token}");
        match get_json(USAGE_URL, &[("Cookie", cookie.as_str())]) {
            Ok(v) => Ok(usage(&v)),
            Err(FetchError::Auth(_)) => Err(FetchError::Auth(crate::i18n::t("인증 실패 — Cursor 에서 다시 로그인하세요", "Auth failed — log in again in Cursor").into())),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b64() {
        assert_eq!(base64url_decode("eyJhIjoxfQ").unwrap(), br#"{"a":1}"#);
        assert_eq!(base64url_decode("aGk").unwrap(), b"hi");
    }
}
