//! OpenAI Codex (ChatGPT 계정 로그인) 사용량: 5시간 / 주간 한도 사용률.
//!
//! 토큰 위치: $CODEX_HOME/auth.json (기본 ~/.codex/auth.json)
//!   { "tokens": { "access_token", "account_id", ... }, "OPENAI_API_KEY": ... }
//! API: GET https://chatgpt.com/backend-api/wham/usage
//!   { "plan_type": "plus", "rate_limit": { "primary_window": {"used_percent", "reset_at", "limit_window_seconds"},
//!     "secondary_window": {...} }, "credits": { "has_credits", "unlimited", "balance" } }

use std::path::PathBuf;

use serde_json::Value;

use super::http::{get_json, num};
use super::time::window_label;
use super::{FetchError, FetchResult, Provider};
use crate::state::{ProviderUsage, UsageBar};

const USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";

pub struct Codex;

fn auth_file() -> Option<PathBuf> {
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".codex")))?;
    Some(home.join("auth.json"))
}

fn capitalize(s: &str) -> String {
    s.chars().take(1).flat_map(char::to_uppercase).chain(s.chars().skip(1)).collect()
}

fn window(w: Option<&Value>) -> Option<UsageBar> {
    let w = w.filter(|w| w.is_object())?;
    let pct = num(w.get("used_percent"))?;
    let secs = num(w.get("limit_window_seconds")).unwrap_or(0.0) as i64;
    Some(UsageBar {
        label: window_label(secs),
        pct,
        reset_at: num(w.get("reset_at")).map(|n| n as i64).filter(|n| *n > 0),
        extra: None,
    })
}

fn usage(v: &Value) -> ProviderUsage {
    let rl = v.get("rate_limit");
    let bars: Vec<UsageBar> = [
        window(rl.and_then(|r| r.get("primary_window"))),
        window(rl.and_then(|r| r.get("secondary_window"))),
    ]
    .into_iter()
    .flatten()
    .collect();

    let mut notes = Vec::new();
    if let Some(c) = v.get("credits") {
        if c.get("unlimited").and_then(Value::as_bool) == Some(true) {
            notes.push(crate::i18n::t("크레딧 무제한", "Unlimited credits").into());
        } else if c.get("has_credits").and_then(Value::as_bool) == Some(true) {
            if let Some(b) = num(c.get("balance")) {
                notes.push((if crate::i18n::ko() { format!("크레딧 잔액 {b:.0}") } else { format!("Credits left {b:.0}") }));
            }
        }
    }
    let plan = v.get("plan_type").and_then(Value::as_str).filter(|s| !s.is_empty()).map(capitalize);
    ProviderUsage { plan, bars, notes, ..Default::default() }
}

impl Provider for Codex {
    fn fetch(&mut self) -> FetchResult {
        let path = auth_file().ok_or(FetchError::NotConfigured)?;
        let text = std::fs::read_to_string(path).map_err(|_| FetchError::NotConfigured)?;
        let v: Value = serde_json::from_str(&text).map_err(|_| FetchError::NotConfigured)?;

        let tokens = v.get("tokens");
        let token = tokens.and_then(|t| t.get("access_token")).and_then(Value::as_str).filter(|t| !t.is_empty());
        let Some(token) = token else {
            return if v.get("OPENAI_API_KEY").and_then(Value::as_str).is_some_and(|k| !k.is_empty()) {
                Err(FetchError::Auth(crate::i18n::t("API 키 로그인은 사용량 조회 불가 (ChatGPT 로그인 필요)", "API-key login has no usage data (ChatGPT login required)").into()))
            } else {
                Err(FetchError::NotConfigured)
            };
        };
        let account = tokens.and_then(|t| t.get("account_id")).and_then(Value::as_str).unwrap_or("");

        let auth = format!("Bearer {token}");
        let mut headers = vec![("Authorization", auth.as_str())];
        if !account.is_empty() {
            headers.push(("ChatGPT-Account-Id", account));
        }
        match get_json(USAGE_URL, &headers) {
            Ok(v) => Ok(usage(&v)),
            Err(FetchError::Auth(_)) => Err(FetchError::Auth(crate::i18n::t("토큰 만료 — codex 를 실행하면 갱신됩니다", "Token expired — run codex to refresh").into())),
            Err(e) => Err(e),
        }
    }
}
