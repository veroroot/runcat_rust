//! HTTPS GET + JSON. 토큰이 다른 호스트로 새지 않도록 리다이렉트는 따라가지 않는다.

use std::sync::OnceLock;
use std::time::Duration;

use serde_json::Value;

use super::FetchError;

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .redirects(0)
            .user_agent(concat!("RunCat/", env!("CARGO_PKG_VERSION")))
            .build()
    })
}

pub fn get_json(url: &str, headers: &[(&str, &str)]) -> Result<Value, FetchError> {
    let mut req = agent().get(url).set("Accept", "application/json");
    for (k, v) in headers {
        req = req.set(k, v);
    }
    match req.call() {
        Ok(resp) => {
            let body = resp.into_string().map_err(|_| FetchError::Transient(crate::i18n::t("응답 읽기 실패", "Failed to read response").into()))?;
            serde_json::from_str(&body).map_err(|_| FetchError::Transient(crate::i18n::t("응답 형식 오류", "Unexpected response format").into()))
        }
        Err(ureq::Error::Status(code @ (401 | 403), _)) => Err(FetchError::Auth((if crate::i18n::ko() { format!("인증 실패 (HTTP {code})") } else { format!("Auth failed (HTTP {code})") }))),
        Err(ureq::Error::Status(429, resp)) => {
            let secs = resp.header("retry-after").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(300);
            Err(FetchError::RateLimited(secs))
        }
        Err(ureq::Error::Status(code, _)) => Err(FetchError::Transient(format!("HTTP {code}"))),
        Err(ureq::Error::Transport(_)) => Err(FetchError::Transient(crate::i18n::t("네트워크 오류", "Network error").into())),
    }
}

/// JSON 값을 f64 로 (숫자 또는 숫자 문자열).
pub fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}
