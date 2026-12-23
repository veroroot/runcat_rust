//! Claude (Claude Code 로그인) 사용량: 5시간 / 주간 한도 사용률.
//!
//! 토큰 위치: macOS Keychain "Claude Code-credentials" (없으면 ~/.claude/.credentials.json)
//!   { "claudeAiOauth": { "accessToken", "expiresAt"(ms), "subscriptionType", "rateLimitTier", ... } }
//! API: GET https://api.anthropic.com/api/oauth/usage  (anthropic-beta: oauth-2025-04-20)
//!   { "five_hour": {"utilization": 42.0, "resets_at": "..."}, "seven_day": {...}, ... }
//!
//! Keychain 은 Apple 서명된 `/usr/bin/security` 로 읽는다. 처음 한 번 macOS 가 접근 허용을 묻는데,
//! "항상 허용"을 누르면 TrayPaws 를 다시 빌드해도 다시 묻지 않는다 (앱 서명과 무관).

use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::process::Command;
#[cfg(target_os = "macos")]
use std::time::Duration;

use serde_json::Value;

use super::http::{get_json, num};
use super::time::{now_unix, parse_timestamp};
#[cfg(target_os = "macos")]
use super::run_command;
use super::{FetchError, FetchResult, Provider};
use crate::state::{ProviderUsage, UsageBar};

#[cfg(target_os = "macos")]
const KEYCHAIN_SERVICE: &str = "Claude Code-credentials";
const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
/// 토큰의 계정 · 조직 정보 (Claude Code 와 Desktop 이 같은 계정인지 가릴 때만 쓴다)
const PROFILE_URL: &str = "https://api.anthropic.com/api/oauth/profile";
const BETA: &str = "oauth-2025-04-20";
/// Keychain 접근이 거부되면 이 시간 동안 다시 묻지 않는다 (대화상자 반복 방지).
/// 다시 시도하려면 TrayPaws 를 재시작하면 된다.
/// 벽시계(unix 초) 기준: Instant 는 잠자기 동안 멈춰 실제로는 며칠씩 늘어날 수 있다.
#[cfg(target_os = "macos")]
pub(crate) const KEYCHAIN_BACKOFF_SECS: i64 = 24 * 60 * 60;
/// security 의 errSecItemNotFound 종료 코드
#[cfg(target_os = "macos")]
const SECURITY_NOT_FOUND: i32 = 44;
/// Keychain 허용 대화상자에 응답하지 않으면 이 시간 뒤 포기 (거부로 간주)
#[cfg(target_os = "macos")]
const KEYCHAIN_TIMEOUT: Duration = Duration::from_secs(120);

struct Creds {
    token: String,
    expires_at_ms: Option<i64>,
    plan: Option<String>,
}

impl Creds {
    fn expired(&self) -> bool {
        // 1분 여유
        self.expires_at_ms.is_some_and(|ms| ms / 1000 <= now_unix() + 60)
    }
}

pub struct Claude {
    creds: Option<Creds>,
    /// unix 초
    #[cfg(target_os = "macos")]
    keychain_blocked_until: Option<i64>,
}

#[cfg(target_os = "macos")]
pub(crate) enum KeychainRead {
    Found(String),
    NotFound,
    Denied,
}

/// 키체인 항목의 비밀값을 `/usr/bin/security` 로 읽는다 (처음 한 번 macOS 가 허용을 묻는다).
#[cfg(target_os = "macos")]
pub(crate) fn read_keychain(service: &str, account: Option<&str>) -> KeychainRead {
    let mut cmd = Command::new("/usr/bin/security");
    cmd.args(["find-generic-password", "-s", service]);
    if let Some(a) = account {
        cmd.args(["-a", a]);
    }
    let out = run_command(cmd.arg("-w"), KEYCHAIN_TIMEOUT);
    match out {
        Some(o) if o.status.success() => {
            let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if s.is_empty() {
                KeychainRead::NotFound
            } else {
                KeychainRead::Found(s)
            }
        }
        Some(o) if o.status.code() == Some(SECURITY_NOT_FOUND) => KeychainRead::NotFound,
        _ => KeychainRead::Denied,
    }
}

fn credentials_file() -> Option<PathBuf> {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| super::home_dir().map(|h| h.join(".claude")))?;
    Some(dir.join(".credentials.json"))
}

/// subscriptionType / rateLimitTier → "Max 20x", "Pro" 등.
pub(crate) fn plan_name(oauth: &Value) -> Option<String> {
    let sub = oauth.get("subscriptionType").and_then(Value::as_str).filter(|s| !s.is_empty())?;
    let mut name: String = sub.chars().take(1).flat_map(char::to_uppercase).chain(sub.chars().skip(1)).collect();
    let tier = oauth.get("rateLimitTier").and_then(Value::as_str).unwrap_or("");
    if let Some(mult) = tier.rsplit('_').next().filter(|m| m.ends_with('x') && m[..m.len() - 1].parse::<u32>().is_ok()) {
        name = format!("{name} {mult}");
    }
    Some(name)
}

fn parse_creds(json: &str) -> Option<Creds> {
    let v: Value = serde_json::from_str(json).ok()?;
    let oauth = v.get("claudeAiOauth")?;
    let token = oauth.get("accessToken")?.as_str().filter(|t| !t.is_empty())?.to_string();
    Some(Creds { token, expires_at_ms: num(oauth.get("expiresAt")).map(|n| n as i64), plan: plan_name(oauth) })
}

impl Claude {
    pub fn new() -> Self {
        Self {
            creds: None,
            #[cfg(target_os = "macos")]
            keychain_blocked_until: None,
        }
    }

    fn load_creds(&mut self) -> Option<Creds> {
        // macOS 는 Keychain 을 먼저 보고, Windows 는 파일(~/.claude/.credentials.json)만 쓴다.
        #[cfg(target_os = "macos")]
        if self.keychain_blocked_until.map_or(true, |t| now_unix() >= t) {
            match read_keychain(KEYCHAIN_SERVICE, None) {
                KeychainRead::Found(json) => {
                    if let Some(c) = parse_creds(&json) {
                        return Some(c);
                    }
                }
                KeychainRead::NotFound => {}
                KeychainRead::Denied => self.keychain_blocked_until = Some(now_unix() + KEYCHAIN_BACKOFF_SECS),
            }
        }
        let json = std::fs::read_to_string(credentials_file()?).ok()?;
        parse_creds(&json)
    }

    pub(crate) fn usage(v: &Value) -> ProviderUsage {
        let mut bars = Vec::new();
        for (key, label) in [
            ("five_hour", "5h"),
            ("seven_day", "7d"),
            ("seven_day_opus", "7d Opus"),
            ("seven_day_sonnet", "7d Sonnet"),
        ] {
            let Some(w) = v.get(key).filter(|w| w.is_object()) else { continue };
            let Some(pct) = num(w.get("utilization")) else { continue };
            bars.push(UsageBar {
                label: label.into(),
                pct,
                reset_at: w.get("resets_at").and_then(Value::as_str).and_then(parse_timestamp),
                extra: None,
            });
        }
        if let Some(extra) = v.get("extra_usage").filter(|e| e.get("is_enabled").and_then(Value::as_bool) == Some(true)) {
            if let Some(pct) = num(extra.get("utilization")) {
                bars.push(UsageBar { label: "Extra".into(), pct, reset_at: None, extra: None });
            }
        }
        ProviderUsage { bars, ..Default::default() }
    }
}

fn request(creds: &Creds) -> Result<Value, FetchError> {
    request_with_token(&creds.token)
}

/// 접근 토큰 하나로 사용량 엔드포인트를 호출한다 (Claude Code · Claude Desktop 공용).
pub(crate) fn request_with_token(token: &str) -> Result<Value, FetchError> {
    get_with_token(USAGE_URL, token)
}

fn get_with_token(url: &str, token: &str) -> Result<Value, FetchError> {
    let auth = format!("Bearer {token}");
    get_json(url, &[("Authorization", auth.as_str()), ("anthropic-beta", BETA), ("User-Agent", "claude-code/2.1.0")])
}

/// 토큰이 속한 조직 UUID. 못 얻으면 None (호출하는 쪽은 "다른 계정"으로 간주).
/// `.claude.json` 의 계정 정보는 실제 토큰의 계정과 다를 수 있어 쓰지 않는다.
pub(crate) fn org_uuid(token: &str) -> Option<String> {
    let v = get_with_token(PROFILE_URL, token).ok()?;
    v.get("organization")?.get("uuid")?.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

/// Claude Code 가 저장해 둔 만료되지 않은 접근 토큰 (Windows 는 파일에만 저장된다).
#[cfg(windows)]
pub(crate) fn code_token() -> Option<String> {
    let json = std::fs::read_to_string(credentials_file()?).ok()?;
    parse_creds(&json).filter(|c| !c.expired()).map(|c| c.token)
}

/// macOS: "Claude" 줄이 마지막으로 쓴 토큰 (토큰, 만료 ms). 메모리에만 둔다.
/// Claude Desktop 쪽에서 키체인을 한 번 더 읽어 허용 창이 또 뜨는 일이 없도록 Claude 조회가 채워 둔다.
#[cfg(target_os = "macos")]
static CODE_TOKEN: std::sync::Mutex<Option<(String, Option<i64>)>> = std::sync::Mutex::new(None);

/// Claude Code 의 만료되지 않은 접근 토큰 (macOS: 같은 실행 중 "Claude" 줄이 읽어 둔 것).
#[cfg(target_os = "macos")]
pub(crate) fn code_token() -> Option<String> {
    let guard = CODE_TOKEN.lock().ok()?;
    let (token, expires_at_ms) = guard.as_ref()?;
    let c = Creds { token: token.clone(), expires_at_ms: *expires_at_ms, plan: None };
    (!c.expired()).then_some(c.token)
}

#[cfg(target_os = "macos")]
fn remember_code_token(creds: Option<&Creds>) {
    if let Ok(mut g) = CODE_TOKEN.lock() {
        *g = creds.map(|c| (c.token.clone(), c.expires_at_ms));
    }
}

impl Provider for Claude {
    fn fetch(&mut self) -> FetchResult {
        if self.creds.as_ref().map_or(true, Creds::expired) {
            self.creds = self.load_creds();
        }
        #[cfg(target_os = "macos")]
        remember_code_token(self.creds.as_ref());
        let Some(creds) = &self.creds else { return Err(FetchError::NotConfigured) };
        if creds.expired() {
            return Err(FetchError::Expired(crate::i18n::t("토큰 만료 — claude 를 실행하면 갱신됩니다", "Token expired — run claude to refresh").into()));
        }

        let mut result = request(creds);
        if matches!(result, Err(FetchError::Auth(_))) {
            // claude 가 그 사이 토큰을 갱신해 예전 토큰이 무효가 된 경우: 저장소의 새 토큰으로 한 번 더.
            let old = creds.token.clone();
            self.creds = self.load_creds();
            if let Some(fresh) = self.creds.as_ref().filter(|c| c.token != old && !c.expired()) {
                result = request(fresh);
            }
            #[cfg(target_os = "macos")]
            remember_code_token(self.creds.as_ref());
        }
        let plan = self.creds.as_ref().and_then(|c| c.plan.clone());
        match result {
            Ok(v) => Ok(ProviderUsage { plan, ..Self::usage(&v) }),
            Err(FetchError::Auth(_)) => {
                // 다음 회차에 저장소에서 새 토큰을 다시 읽는다.
                self.creds = None;
                #[cfg(target_os = "macos")]
                remember_code_token(None);
                Err(FetchError::Auth(crate::i18n::t("인증 실패 — claude 에서 다시 로그인하세요", "Auth failed — log in again in claude").into()))
            }
            Err(e) => Err(e),
        }
    }
}
