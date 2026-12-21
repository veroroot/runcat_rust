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
//! Claude Code 와 같은 조직(계정)이면 "Claude" 줄과 같은 값이므로 이 줄은 숨긴다.
//! 공개 문서에 없는 형식이라 Desktop 업데이트로 바뀔 수 있다. 못 읽으면 이유를 표시하거나 숨긴다.

use super::{FetchResult, Provider};

pub struct ClaudeDesktop {
    #[cfg(windows)]
    orgs: windows_impl::OrgCache,
}

impl ClaudeDesktop {
    pub fn new() -> Self {
        Self {
            #[cfg(windows)]
            orgs: Default::default(),
        }
    }
}

impl Provider for ClaudeDesktop {
    fn fetch(&mut self) -> FetchResult {
        #[cfg(windows)]
        {
            windows_impl::fetch(&mut self.orgs)
        }
        #[cfg(not(windows))]
        {
            // macOS 는 저장 방식이 달라 아직 지원하지 않는다 → 메뉴에서 숨김.
            Err(super::FetchError::NotConfigured)
        }
    }
}

/// 복호화한 토큰 캐시 해석. OS 와 무관한 부분이라 테스트는 모든 OS 에서 돈다.
#[cfg(any(windows, test))]
mod parse {
    use serde_json::Value;

    use super::super::claude;
    use super::super::http::num;

    /// 사용량 조회에 쓸 수 있는 토큰 하나
    pub struct Token {
        pub token: String,
        pub plan: Option<String>,
        pub expires_ms: i64,
    }

    /// 복호화한 캐시 JSON 에서 토큰 후보를 모은다.
    pub fn tokens_from_cache(plain: &[u8]) -> Vec<Token> {
        let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(plain) else { return Vec::new() };
        map.iter().filter_map(|(key, v)| parse_entry(key, v)).collect()
    }

    /// 사용량 조회에 쓸 수 있는 항목만 Token 으로 (user:profile 스코프 + 접근 토큰 + 만료 시각).
    fn parse_entry(entry_key: &str, v: &Value) -> Option<Token> {
        // 키: acct:<계정>|<...>:<조직>:https://api.anthropic.com:<공백으로 구분된 스코프들>
        // 첫 스코프는 주소 뒤에 ':' 로 붙어 있다.
        let has_profile = entry_key.split(' ').any(|s| s == "user:profile" || s.ends_with(":user:profile"));
        if !has_profile {
            return None;
        }
        let token = v.get("token")?.as_str().filter(|t| !t.is_empty())?.to_string();
        let expires_ms = num(v.get("expiresAt")).map(|n| n as i64)?;
        Some(Token { token, plan: claude::plan_name(v), expires_ms })
    }

    /// 만료되지 않은 것 중 만료가 가장 늦은(가장 최근에 갱신된) 토큰.
    pub fn pick_token(tokens: Vec<Token>, now_ms: i64) -> Option<Token> {
        tokens.into_iter().filter(|t| t.expires_ms > now_ms).max_by_key(|t| t.expires_ms)
    }

    /// JSON 값에서 바이트 꺼내기: base64 문자열 또는 {type:"Buffer",data:[..]}.
    pub fn bytes_from_json(v: &Value) -> Option<Vec<u8>> {
        match v {
            Value::String(s) => base64_decode(s),
            Value::Object(o) => {
                let arr = o.get("data")?.as_array()?;
                arr.iter().map(|n| n.as_u64().and_then(|b| u8::try_from(b).ok())).collect()
            }
            _ => None,
        }
    }

    /// 표준 · URL-safe base64 모두 받는다 (패딩은 있어도 없어도 됨).
    pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        let mut out = Vec::with_capacity(s.len() * 3 / 4);
        let (mut buf, mut bits) = (0u32, 0u32);
        for c in s.bytes() {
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

    #[cfg(test)]
    mod tests {
        use super::*;

        const HOST: &str = "https://api.anthropic.com";

        fn cache(entries: &[(String, &str, i64)]) -> Vec<u8> {
            let map: serde_json::Map<String, Value> = entries
                .iter()
                .map(|(key, token, exp)| {
                    let v = serde_json::json!({
                        "token": token,
                        "refreshToken": "never-used",
                        "expiresAt": exp,
                        "subscriptionType": "max",
                        "rateLimitTier": "default_claude_max_20x",
                    });
                    (key.clone(), v)
                })
                .collect();
            serde_json::to_vec(&Value::Object(map)).unwrap()
        }

        #[test]
        fn base64_standard_urlsafe_and_padding() {
            assert_eq!(base64_decode("aGk=").unwrap(), b"hi");
            assert_eq!(base64_decode("aGk").unwrap(), b"hi");
            assert_eq!(base64_decode("+/8=").unwrap(), [0xfb, 0xff]);
            assert_eq!(base64_decode("-_8").unwrap(), [0xfb, 0xff]);
            assert_eq!(base64_decode("RFBBUEk=").unwrap(), b"DPAPI");
            assert!(base64_decode("not base64!").is_none());
            assert!(base64_decode("").is_none());
        }

        #[test]
        fn bytes_from_json_formats() {
            let expect = b"v10".to_vec();
            assert_eq!(bytes_from_json(&serde_json::json!("djEw")).unwrap(), expect);
            assert_eq!(bytes_from_json(&serde_json::json!({"type": "Buffer", "data": [118, 49, 48]})).unwrap(), expect);
            assert!(bytes_from_json(&serde_json::json!({"data": [300]})).is_none());
            assert!(bytes_from_json(&serde_json::json!(5)).is_none());
        }

        #[test]
        fn picks_latest_unexpired_profile_token() {
            let now = 1_000_000;
            let plain = cache(&[
                (format!("acct:a|app1:org1:{HOST}:user:inference user:profile"), "old", now + 10),
                (format!("acct:a|app2:org1:{HOST}:user:profile user:inference"), "new", now + 500),
                (format!("acct:a|app3:org1:{HOST}:user:office"), "office", now + 9_000),
                (format!("acct:a|app4:org1:{HOST}:user:inference user:profilex"), "bad-scope", now + 9_000),
                (format!("acct:b|app5:org2:{HOST}:user:profile user:sessions:claude_code"), "expired", now - 1),
            ]);
            let tokens = tokens_from_cache(&plain);
            assert_eq!(tokens.len(), 3, "user:profile 이 없는 항목은 빠진다");
            let t = pick_token(tokens, now).unwrap();
            assert_eq!(t.token, "new");
            assert_eq!(t.expires_ms, now + 500);
            assert_eq!(t.plan.as_deref(), Some("Max 20x"));
        }

        #[test]
        fn nothing_usable() {
            assert!(tokens_from_cache(b"not json").is_empty());
            assert!(tokens_from_cache(b"[1,2]").is_empty());
            let plain = cache(&[(format!("acct:a|x:org:{HOST}:user:profile"), "t", 5)]);
            assert!(pick_token(tokens_from_cache(&plain), 10).is_none(), "모두 만료");
        }
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::collections::HashMap;
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::path::{Path, PathBuf};
    use std::time::UNIX_EPOCH;

    use serde_json::Value;

    use super::parse::{base64_decode, bytes_from_json, pick_token, tokens_from_cache, Token};
    use super::super::claude::{self, Claude};
    use super::super::time::now_unix;
    use super::super::{FetchError, FetchResult};
    use crate::state::ProviderUsage;
    use crate::win::dpapi;

    /// 토큰(해시) → 조직 UUID. 토큰이 갱신되면 새로 한 번 묻는다 (토큰 원문은 보관하지 않음).
    #[derive(Default)]
    pub struct OrgCache(HashMap<u64, String>);

    impl OrgCache {
        fn org(&mut self, token: &str) -> Option<String> {
            let mut h = DefaultHasher::new();
            token.hash(&mut h);
            let key = h.finish();
            if let Some(org) = self.0.get(&key) {
                return Some(org.clone());
            }
            let org = claude::org_uuid(token)?;
            if self.0.len() >= 8 {
                self.0.clear();
            }
            self.0.insert(key, org.clone());
            Some(org)
        }

        /// 두 토큰이 같은 조직인지. 확인하지 못하면 false (= 따로 표시).
        fn same(&mut self, a: &str, b: &str) -> bool {
            match (self.org(a), self.org(b)) {
                (Some(x), Some(y)) => x == y,
                _ => false,
            }
        }
    }

    pub fn fetch(orgs: &mut OrgCache) -> FetchResult {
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
        let Some(tok) = pick_token(tokens, now_unix().saturating_mul(1000)) else {
            return Err(FetchError::Expired(
                crate::i18n::t("Claude Desktop 을 실행하면 갱신됩니다", "Open Claude Desktop to refresh").into(),
            ));
        };
        // Claude Code 와 같은 조직이면 "Claude" 줄과 같은 값 → 중복 표시하지 않는다.
        if claude::code_token().is_some_and(|code| orgs.same(&code, &tok.token)) {
            return Err(FetchError::NotConfigured);
        }
        let v = claude::request_with_token(&tok.token)?;
        Ok(ProviderUsage { plan: tok.plan, ..Claude::usage(&v) })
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

    /// config.json 의 토큰 캐시를 풀어 토큰 후보를 모은다 (V2 우선, 없으면 V1).
    fn read_tokens(dir: &Path, key: &[u8]) -> Option<Vec<Token>> {
        let text = std::fs::read_to_string(dir.join("config.json")).ok()?;
        let cfg: Value = serde_json::from_str(&text).ok()?;
        for cache_key in ["oauth:tokenCacheV2", "oauth:tokenCache"] {
            let Some(blob) = cfg.get(cache_key).and_then(bytes_from_json) else { continue };
            let Some(plain) = dpapi::decrypt_v10(&blob, key) else { continue };
            let tokens = tokens_from_cache(&plain);
            if !tokens.is_empty() {
                return Some(tokens);
            }
        }
        None
    }
}
