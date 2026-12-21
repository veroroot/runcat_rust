//! Claude **Desktop** 앱의 로그인으로 사용량을 조회한다 (Windows 전용, 설정에서 켜야 동작).
//!
//! Claude Code 와 다른 계정을 Desktop 에서 쓰는 경우를 위해, Desktop 이 저장해 둔 OAuth
//! 접근 토큰을 **읽기만** 해서 Claude Code 와 같은 사용량 엔드포인트를 호출한다. 갱신하지 않는다.
//!
//! 저장 위치 (Microsoft Store 설치판): `%LOCALAPPDATA%\Claude-Data\<설치별 접미사>\`
//!   - `config.json` 의 `oauth:tokenCacheV2` / `oauth:tokenCache` 값은 "v10" AES-256-GCM blob,
//!     풀면 `{ "acct:<계정>|...:<scopes>": { token, expiresAt(ms), subscriptionType, ... }, ... }`.
//!   - AES 키는 `Local State` 의 `os_crypt.encrypted_key` (DPAPI 로 싸여 있음).
//!
//! 공개 문서에 없는 형식이라 Desktop 업데이트로 바뀔 수 있다. 못 읽으면 조용히 숨긴다.

use super::{FetchResult, Provider};

pub struct ClaudeDesktop;

impl ClaudeDesktop {
    pub fn new() -> Self {
        Self
    }
}

impl Provider for ClaudeDesktop {
    fn fetch(&mut self) -> FetchResult {
        #[cfg(windows)]
        {
            windows_impl::fetch()
        }
        #[cfg(not(windows))]
        {
            // macOS 는 저장 방식이 달라 아직 지원하지 않는다 → 메뉴에서 숨김.
            Err(super::FetchError::NotConfigured)
        }
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::path::{Path, PathBuf};
    use std::time::UNIX_EPOCH;

    use serde_json::Value;

    use super::super::claude::{self, Claude};
    use super::super::http::num;
    use super::super::time::now_unix;
    use super::super::{FetchError, FetchResult};
    use crate::state::ProviderUsage;
    use crate::win::dpapi;

    pub fn fetch() -> FetchResult {
        if !crate::win::prefs::get_bool(crate::common::KEY_CLAUDE_DESKTOP, false) {
            return Err(FetchError::NotConfigured);
        }
        let dir = data_dir().ok_or(FetchError::NotConfigured)?;
        let missing = || {
            FetchError::Transient(
                crate::i18n::t("Claude Desktop 로그인을 읽지 못했습니다", "Could not read the Claude Desktop login").into(),
            )
        };
        let key = aes_key(&dir).ok_or_else(missing)?;
        let tokens = read_tokens(&dir, &key).ok_or_else(missing)?;
        let Some(tok) = pick_token(tokens) else {
            return Err(FetchError::Expired(
                crate::i18n::t("Claude Desktop 을 실행하면 갱신됩니다", "Open Claude Desktop to refresh").into(),
            ));
        };
        let v = claude::request_with_token(&tok.token)?;
        Ok(ProviderUsage { plan: tok.plan, ..Claude::usage(&v) })
    }

    /// 사용 가능한 토큰 하나
    struct Token {
        token: String,
        plan: Option<String>,
        expires_ms: i64,
    }

    /// 데이터 폴더: Store 설치판(`Claude-Data\*`) 우선, 없으면 비-Store(`%APPDATA%\Claude`).
    fn data_dir() -> Option<PathBuf> {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let base = Path::new(&local).join("Claude-Data");
            if let Ok(entries) = std::fs::read_dir(&base) {
                // 설치별 접미사는 고정값이 아니므로, config.json 이 있는 폴더 중 가장 최근 것을 쓴다.
                let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
                for e in entries.flatten() {
                    let p = e.path();
                    if !p.join("config.json").exists() {
                        continue;
                    }
                    let m = e.metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
                    if best.as_ref().is_none_or(|(bm, _)| m > *bm) {
                        best = Some((m, p));
                    }
                }
                if let Some((_, p)) = best {
                    return Some(p);
                }
            }
        }
        let appdata = std::env::var_os("APPDATA")?;
        let p = Path::new(&appdata).join("Claude");
        p.join("config.json").exists().then_some(p)
    }

    /// Local State 의 DPAPI 로 싸인 AES 키를 푼다.
    fn aes_key(dir: &Path) -> Option<Vec<u8>> {
        let text = std::fs::read_to_string(dir.join("Local State")).ok()?;
        let j: Value = serde_json::from_str(&text).ok()?;
        let b64 = j.get("os_crypt")?.get("encrypted_key")?.as_str()?;
        let raw = base64_decode(b64)?;
        let wrapped = raw.strip_prefix(b"DPAPI")?;
        dpapi::unprotect(wrapped).filter(|k| k.len() == 32)
    }

    /// config.json 의 토큰 캐시를 풀어 사용 가능한 토큰 후보를 모은다 (V2 우선, 없으면 V1).
    fn read_tokens(dir: &Path, key: &[u8]) -> Option<Vec<Token>> {
        let text = std::fs::read_to_string(dir.join("config.json")).ok()?;
        let cfg: Value = serde_json::from_str(&text).ok()?;
        for cache_key in ["oauth:tokenCacheV2", "oauth:tokenCache"] {
            let Some(blob) = cfg.get(cache_key).and_then(bytes_from_json) else { continue };
            let Some(plain) = dpapi::decrypt_v10(&blob, key) else { continue };
            let Ok(map) = serde_json::from_slice::<Value>(&plain) else { continue };
            let Some(obj) = map.as_object() else { continue };
            let tokens: Vec<Token> = obj.iter().filter_map(|(entry_key, v)| parse_entry(entry_key, v)).collect();
            if !tokens.is_empty() {
                return Some(tokens);
            }
        }
        None
    }

    /// 사용량 조회에 쓸 수 있는 항목만 Token 으로. (user:profile 스코프 + 접근 토큰)
    fn parse_entry(entry_key: &str, v: &Value) -> Option<Token> {
        // 키: acct:<계정>|<...>:<조직>:https://api.anthropic.com:<공백으로 구분된 스코프들>
        if !entry_key.contains("user:profile") {
            return None;
        }
        let token = v.get("token")?.as_str().filter(|t| !t.is_empty())?.to_string();
        let expires_ms = num(v.get("expiresAt")).map(|n| n as i64)?;
        Some(Token { token, plan: claude::plan_name(v), expires_ms })
    }

    /// 만료되지 않은 것 중 만료가 가장 늦은(가장 최근에 갱신된) 토큰.
    fn pick_token(tokens: Vec<Token>) -> Option<Token> {
        let now_ms = now_unix().saturating_mul(1000);
        tokens.into_iter().filter(|t| t.expires_ms > now_ms).max_by_key(|t| t.expires_ms)
    }

    /// JSON 값에서 바이트 꺼내기: base64 문자열, hex 문자열, 또는 {type:"Buffer",data:[..]}.
    fn bytes_from_json(v: &Value) -> Option<Vec<u8>> {
        match v {
            Value::String(s) => base64_decode(s).or_else(|| hex_decode(s)),
            Value::Object(o) => {
                let arr = o.get("data")?.as_array()?;
                Some(arr.iter().filter_map(|n| n.as_u64().map(|b| b as u8)).collect())
            }
            _ => None,
        }
    }

    fn hex_decode(s: &str) -> Option<Vec<u8>> {
        let s = s.trim();
        if s.len() % 2 != 0 || s.is_empty() {
            return None;
        }
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
    }

    /// 표준 · URL-safe base64 모두 받는다 (패딩은 있어도 없어도 됨).
    fn base64_decode(s: &str) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(s.len() * 3 / 4);
        let (mut buf, mut bits) = (0u32, 0u32);
        for c in s.trim().bytes() {
            let v = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' | b'-' => 62,
                b'/' | b'_' => 63,
                b'=' => break,
                b'\r' | b'\n' => continue,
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
}
