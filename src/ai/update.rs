//! 새 버전 확인 (GitHub 릴리스).
//!
//! - 시작하고 1분쯤 뒤 한 번, 그 뒤로는 하루에 한 번 `releases/latest` 의 태그를 지금 버전과 비교한다.
//!   (초안 · 사전 릴리스는 `releases/latest` 가 돌려주지 않는다.)
//! - 새 버전이 있으면 메뉴에 "새 버전 — 다운로드…" 항목이 생기고, 시스템 알림은 버전마다 한 번만 보낸다.
//!   보내지 못했으면(알림이 꺼져 있음 등) 알린 것으로 치지 않고 나중에 다시 보낸다.
//! - 다운로드 · 설치는 하지 않는다. 여는 주소는 응답의 링크가 아니라 태그로 직접 만든다.
//! - 설정에서 끌 수 있다 (기본 켜짐). 실패하면 메뉴 · 알림 없이 넘어가고 나중에 다시 확인한다.
//!   마지막 확인 결과와 "지금 확인" 버튼은 설정 창에 있다.

use std::sync::atomic::Ordering;

use super::http::get_json;
use super::time::{local_clock, now_unix};
use super::FetchError;
use crate::common::APP_REPO_URL;
use crate::notify::{self, Alert};
use crate::state::{Shared, TaskStatus};

/// 저장소 번호로 조회한다: 저장소 이름이 바뀌면 이름 주소는 301 을 돌려주는데, `http` 는 리다이렉트를 따라가지 않는다.
const LATEST_URL: &str = "https://api.github.com/repositories/1501390355/releases/latest";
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

fn fetch_latest_tag() -> Result<String, String> {
    let v = get_json(LATEST_URL, &[("X-GitHub-Api-Version", "2022-11-28")]).map_err(failure_text)?;
    let flag = |k: &str| v.get(k).and_then(serde_json::Value::as_bool).unwrap_or(false);
    match v.get("tag_name").and_then(serde_json::Value::as_str) {
        Some(tag) if !flag("draft") && !flag("prerelease") && parse_version(tag).is_some() => Ok(tag.to_string()),
        _ => Err(crate::i18n::t("릴리스 정보를 읽지 못함", "Could not read the release info").into()),
    }
}

/// 조회 실패를 설정 창에 보여 줄 말로. (토큰 없이 요청하므로 403 은 로그인 문제가 아니라 요청 한도다.)
fn failure_text(e: FetchError) -> String {
    match e {
        FetchError::Auth(_) | FetchError::RateLimited(_) => {
            crate::i18n::t("GitHub 요청 한도 초과", "GitHub rate limit reached").into()
        }
        FetchError::Transient(m) | FetchError::Expired(m) => m,
        FetchError::NotConfigured => String::new(),
    }
}

/// 설정 창의 "지금 확인": AI 스레드를 깨워 바로 확인하게 한다 (자동 확인이 꺼져 있어도 동작).
pub fn check_now(shared: &Shared) {
    shared.lock().update_status = TaskStatus::Pending;
    shared.update_now.store(true, Ordering::Relaxed);
    shared.ai.wake();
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

    /// 다음 확인까지 남은 초. 꺼져 있으면 None. 조회 스레드가 이보다 오래 자지 않게 한다.
    pub fn secs_until_due(&self) -> Option<u64> {
        (self.was_on == Some(true)).then(|| u64::try_from(self.due - now_unix()).unwrap_or(0))
    }

    pub fn tick(&mut self, shared: &Shared) {
        let on = shared.update_check.load(Ordering::Relaxed);
        let forced = shared.update_now.swap(false, Ordering::Relaxed);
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
        if !forced && (!on || now < self.due) {
            return;
        }
        let latest = fetch_latest_tag();
        let before = self.notified.clone();
        // 자동 확인을 끈 채 "지금 확인" 만 누른 경우에는 결과를 창에만 보여 준다.
        self.apply(shared, now, latest, on, notify::send_checked);
        if let Some(v) = self.notified.as_deref().filter(|v| before.as_deref() != Some(*v)) {
            save_notified(v);
        }
    }

    /// 확인 결과를 상태에 반영하고, 아직 알리지 않은 새 버전이면 알림을 보낸다.
    fn apply(
        &mut self,
        shared: &Shared,
        now: i64,
        latest: Result<String, String>,
        alert: bool,
        send: impl Fn(&Alert) -> Result<(), String>,
    ) {
        let at = local_clock(now);
        let newer = match latest {
            Ok(tag) => newer_than_current(&tag),
            Err(reason) => {
                self.due = now + RETRY_SECS;
                shared.lock().update_status =
                    TaskStatus::Failed(crate::tr!("확인 실패: {reason} · {at}", "Check failed: {reason} · {at}"));
                return;
            }
        };
        self.due = now + INTERVAL_SECS;
        {
            let mut s = shared.lock();
            s.update_status = TaskStatus::Done(match &newer {
                Some(v) => crate::tr!("새 버전 v{v} 이 있습니다 · {at} 확인", "v{v} is available · checked {at}"),
                None => crate::tr!("최신 버전입니다 · {at} 확인", "You are up to date · checked {at}"),
            });
            if s.update != newer {
                s.update.clone_from(&newer);
                s.needs_update = true;
            }
        }
        let Some(version) = newer.filter(|v| alert && self.notified.as_deref() != Some(v.as_str())) else { return };
        let sent = send(&Alert {
            title: crate::tr!("TrayPaws 새 버전 v{version}", "TrayPaws v{version} is available"),
            body: crate::tr!(
                "지금 버전은 v{}. 누르면 다운로드 페이지가 열립니다.",
                "You have v{}. Click to open the download page.",
                env!("CARGO_PKG_VERSION")
            ),
            url: Some(release_url(&version)),
        });
        match sent {
            Ok(()) => {
                self.notified = Some(version);
                let mut s = shared.lock();
                if matches!(s.notify_status, TaskStatus::Failed(_)) {
                    s.notify_status = TaskStatus::Idle;
                }
            }
            Err(reason) => {
                // 알린 것으로 기록하지 않고 나중에 다시 보낸다.
                self.due = now + RETRY_SECS;
                shared.lock().notify_status = TaskStatus::Failed(reason);
            }
        }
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

    fn checker() -> Checker {
        Checker { due: 0, was_on: Some(true), notified: None }
    }

    #[test]
    fn failed_notification_is_sent_again() {
        let shared = Shared::default();
        let mut c = checker();
        let tag = || Ok("v999.0.0".to_string());
        c.apply(&shared, 1_000, tag(), true, |_| Err("off".into()));
        assert_eq!(c.notified, None, "보내지 못했으면 알린 것으로 치지 않는다");
        assert_eq!(c.due, 1_000 + RETRY_SECS);
        assert_eq!(shared.lock().notify_status, TaskStatus::Failed("off".into()));
        assert_eq!(shared.lock().update.as_deref(), Some("999.0.0"), "메뉴 항목은 알림과 상관없이 보인다");

        c.apply(&shared, 2_000, tag(), true, |_| Ok(()));
        assert_eq!(c.notified.as_deref(), Some("999.0.0"));
        assert_eq!(c.due, 2_000 + INTERVAL_SECS);
        c.apply(&shared, 3_000, tag(), true, |_| panic!("같은 버전은 한 번만 알린다"));
    }

    #[test]
    fn check_results_are_shown() {
        let shared = Shared::default();
        let mut c = checker();
        c.apply(&shared, 1_000, Err("offline".into()), true, |_| panic!("실패하면 알리지 않는다"));
        assert!(matches!(&shared.lock().update_status, TaskStatus::Failed(m) if m.contains("offline")));
        assert_eq!(c.due, 1_000 + RETRY_SECS);

        c.apply(&shared, 2_000, Ok(format!("v{}", env!("CARGO_PKG_VERSION"))), true, |_| panic!("최신이면 알리지 않는다"));
        assert!(matches!(shared.lock().update_status, TaskStatus::Done(_)));
        assert_eq!(shared.lock().update, None);

        // 자동 확인을 끈 채 직접 확인: 결과만 보여 주고 알림은 보내지 않는다
        c.apply(&shared, 3_000, Ok("v999.0.0".into()), false, |_| panic!("알리지 않는다"));
        assert_eq!(shared.lock().update.as_deref(), Some("999.0.0"));
        assert_eq!(c.notified, None);
    }

    #[test]
    fn first_check_is_scheduled_within_a_minute() {
        let mut c = checker();
        c.due = now_unix() + FIRST_DELAY_SECS;
        assert!(c.secs_until_due().is_some_and(|s| s <= 60));
        c.due = 0;
        assert_eq!(c.secs_until_due(), Some(0));
        c.was_on = Some(false);
        assert_eq!(c.secs_until_due(), None);
    }
}
