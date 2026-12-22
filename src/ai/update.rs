//! 새 버전 확인 (GitHub 릴리스).
//!
//! - 시작하고 1분쯤 뒤 한 번, 그 뒤로는 하루에 한 번 `releases/latest` 의 태그를 지금 버전과 비교한다.
//!   (초안 · 사전 릴리스는 `releases/latest` 가 돌려주지 않는다.)
//! - 새 버전이 있으면 메뉴에 "새 버전 — 다운로드…" 항목이 생기고, 시스템 알림은 버전마다 한 번만 보낸다.
//! - 다운로드 · 설치는 하지 않는다. 여는 주소는 응답의 링크가 아니라 태그로 직접 만든다.
//! - 설정에서 끌 수 있다 (기본 켜짐). 실패하면 조용히 넘어가고 나중에 다시 확인한다.

use std::sync::atomic::Ordering;

use super::http::get_json;
use super::time::now_unix;
use crate::common::APP_REPO_URL;
use crate::notify::{self, Alert};
use crate::state::Shared;

const LATEST_URL: &str = "https://api.github.com/repos/veroroot/runcat_rust/releases/latest";
/// 시작 후 첫 확인까지 (다른 조회와 겹치지 않게)
const FIRST_DELAY_SECS: i64 = 60;
const INTERVAL_SECS: i64 = 24 * 60 * 60;
/// 실패(오프라인 · GitHub 장애 · 요청 한도) 후 다시 확인까지
const RETRY_SECS: i64 = 6 * 60 * 60;
const STATE_FILE: &str = "update.json";

/// "v0.3.8" / "0.3.8" → (0, 3, 8). 사전 릴리스 표기("-beta" 등)나 다른 형식은 None.
pub fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let s = s.trim();
    let s = s.strip_prefix('v').unwrap_or(s);
    let mut parts = s.split('.');
    let mut next = || -> Option<u32> {
        let p = parts.next()?;
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        p.parse().ok()
    };
    let v = (next()?, next()?, next()?);
    parts.next().is_none().then_some(v)
}

/// 지금 실행 중인 버전보다 새로우면 "0.3.8" 형태로.
pub fn newer_than_current(tag: &str) -> Option<String> {
    let latest = parse_version(tag)?;
    let current = parse_version(env!("CARGO_PKG_VERSION"))?;
    (latest > current).then(|| format!("{}.{}.{}", latest.0, latest.1, latest.2))
}

/// 릴리스 페이지 주소. 버전 문자열을 다시 검사해 저장소 밖 주소가 만들어지지 않게 한다.
pub fn release_url(version: &str) -> String {
    match parse_version(version) {
        Some((a, b, c)) => format!("{APP_REPO_URL}/releases/tag/v{a}.{b}.{c}"),
        None => format!("{APP_REPO_URL}/releases/latest"),
    }
}

fn fetch_latest_tag() -> Option<String> {
    let v = get_json(LATEST_URL, &[("X-GitHub-Api-Version", "2022-11-28")]).ok()?;
    let flag = |k: &str| v.get(k).and_then(serde_json::Value::as_bool).unwrap_or(false);
    if flag("draft") || flag("prerelease") {
        return None;
    }
    v.get("tag_name")?.as_str().map(str::to_string)
}

/// 이미 알린 버전 (다시 켜도 같은 버전은 또 알리지 않도록 파일에 둔다)
fn load_notified() -> Option<String> {
    let bytes = std::fs::read(notify::support_path(STATE_FILE)?).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    v.get("notified")?.as_str().map(str::to_string)
}

fn save_notified(version: &str) {
    let Some(path) = notify::support_path(STATE_FILE) else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, serde_json::json!({ "notified": version }).to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// AI 조회 스레드가 돌 때마다 부르는 확인 일정. 벽시계 기준이라 잠자기 뒤에도 하루가 지났으면 확인한다.
pub struct Checker {
    /// 다음 확인 시각 (unix 초)
    due: i64,
    /// 직전 설정값 (None = 아직 한 번도 안 봄)
    was_on: Option<bool>,
    notified: Option<String>,
}

impl Checker {
    pub fn new() -> Self {
        Self { due: now_unix() + FIRST_DELAY_SECS, was_on: None, notified: load_notified() }
    }

    pub fn tick(&mut self, shared: &Shared) {
        let on = shared.update_check.load(Ordering::Relaxed);
        let now = now_unix();
        match (self.was_on, on) {
            // 설정에서 켜면 바로 확인
            (Some(false), true) => self.due = now,
            // 끄면 표시도 지운다
            (Some(true), false) => {
                let mut s = shared.lock();
                if s.update.take().is_some() {
                    s.needs_update = true;
                }
            }
            _ => {}
        }
        self.was_on = Some(on);
        if !on || now < self.due {
            return;
        }
        let Some(tag) = fetch_latest_tag() else {
            self.due = now + RETRY_SECS;
            return;
        };
        self.due = now + INTERVAL_SECS;
        let newer = newer_than_current(&tag);
        {
            let mut s = shared.lock();
            if s.update != newer {
                s.update.clone_from(&newer);
                s.needs_update = true;
            }
        }
        let Some(version) = newer else { return };
        if self.notified.as_deref() == Some(version.as_str()) {
            return;
        }
        notify::send(&Alert {
            title: crate::tr!("RunCat 새 버전 v{version}", "RunCat v{version} is available"),
            body: crate::tr!(
                "지금 버전은 v{}. 누르면 다운로드 페이지가 열립니다.",
                "You have v{}. Click to open the download page.",
                env!("CARGO_PKG_VERSION")
            ),
            url: Some(release_url(&version)),
        });
        save_notified(&version);
        self.notified = Some(version);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions() {
        assert_eq!(parse_version("v0.3.8"), Some((0, 3, 8)));
        assert_eq!(parse_version("1.10.0"), Some((1, 10, 0)));
        assert_eq!(parse_version(" v2.0.1 "), Some((2, 0, 1)));
        assert_eq!(parse_version("v0.4.0-beta"), None);
        assert_eq!(parse_version("v0.4"), None);
        assert_eq!(parse_version("v0.4.0.1"), None);
        assert_eq!(parse_version("v0.4.x"), None);
        assert_eq!(parse_version("v0..1"), None);
        assert_eq!(parse_version("../evil"), None);
    }

    #[test]
    fn compares_numerically() {
        assert!(parse_version("0.3.10") > parse_version("0.3.9"));
        assert!(parse_version("0.10.0") > parse_version("0.9.9"));
        assert!(parse_version("1.0.0") > parse_version("0.99.99"));
        assert_eq!(newer_than_current(&format!("v{}", env!("CARGO_PKG_VERSION"))), None);
        assert_eq!(newer_than_current("v0.0.1"), None);
        assert_eq!(newer_than_current("v999.0.0").as_deref(), Some("999.0.0"));
    }

    #[test]
    fn release_url_stays_in_repo() {
        assert_eq!(release_url("0.3.8"), format!("{APP_REPO_URL}/releases/tag/v0.3.8"));
        assert_eq!(release_url("v0.3.8/../../x"), format!("{APP_REPO_URL}/releases/latest"));
    }
}
