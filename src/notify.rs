//! AI 사용량 경고 알림.
//!
//! - 한도 막대(예: Claude 5h)가 80%, 95% 를 처음 넘을 때 한 번씩 알린다.
//! - 리셋 시각이 바뀌면(새 창) 다시 알릴 수 있게 초기화한다.
//! - 이미 알린 기준은 파일에 저장해 RunCat 을 다시 켜도 같은 창에서 또 알리지 않는다.
//! - RunCat.app 으로 실행하면 UserNotifications 로, 그 외(cargo run)에는 osascript 로 보낸다.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use block2::{Block, RcBlock};
use objc2::rc::{autoreleasepool, Allocated, Retained};
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol};
use objc2::{class, define_class, msg_send, AllocAnyThread};

use crate::ai::time::reset_in;
use crate::appkit::{ns_string, Id};
use crate::state::ProviderUsage;

#[link(name = "UserNotifications", kind = "framework")]
extern "C" {}

/// 경고 기준 (%)
pub const THRESHOLDS: [f64; 2] = [80.0, 95.0];
/// 같은 창으로 볼 리셋 시각 오차 (서비스가 초 단위로 흔들리는 경우 대비)
const RESET_TOLERANCE_SECS: i64 = 10 * 60;

#[derive(Default)]
pub struct AlertTracker {
    /// "Claude|5h" → (리셋 시각, 이미 알린 기준 개수)
    sent: HashMap<String, (Option<i64>, usize)>,
}

pub struct Alert {
    pub title: String,
    pub body: String,
}

fn same_window(a: Option<i64>, b: Option<i64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() <= RESET_TOLERANCE_SECS,
        (None, None) => true,
        _ => false,
    }
}

/// ~/Library/Application Support/RunCat-Rust/alerts.json
fn state_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/RunCat-Rust/alerts.json"))
}

impl AlertTracker {
    /// 저장된 알림 기록을 읽는다 (없거나 깨졌으면 빈 기록).
    pub fn load() -> Self {
        let Some(path) = state_path() else { return Self::default() };
        let Ok(bytes) = std::fs::read(&path) else { return Self::default() };
        Self::from_json(&bytes, crate::ai::time::now_unix())
    }

    fn from_json(bytes: &[u8], now: i64) -> Self {
        let mut sent = HashMap::new();
        if let Ok(serde_json::Value::Object(map)) = serde_json::from_slice::<serde_json::Value>(bytes) {
            for (key, v) in map {
                let reset = v.get("reset_at").and_then(|r| r.as_i64());
                let level = v.get("level").and_then(|l| l.as_u64()).unwrap_or(0) as usize;
                // 리셋 시각이 지난 기록은 더 이상 의미가 없다.
                if reset.is_some_and(|r| r + RESET_TOLERANCE_SECS > now) {
                    sent.insert(key, (reset, level.min(THRESHOLDS.len())));
                }
            }
        }
        Self { sent }
    }

    fn to_json(&self) -> String {
        let map: serde_json::Map<String, serde_json::Value> = self
            .sent
            .iter()
            .filter(|(_, (reset, level))| reset.is_some() && *level > 0)
            .map(|(k, (reset, level))| (k.clone(), serde_json::json!({ "reset_at": reset, "level": level })))
            .collect();
        serde_json::Value::Object(map).to_string()
    }

    /// 기록 저장 (실패해도 무시: 최악의 경우 재시작 후 한 번 더 알림).
    pub fn save(&self) {
        let Some(path) = state_path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // 쓰는 도중 종료돼도 깨지지 않도록 임시 파일에 쓰고 바꾼다.
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, self.to_json()).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    /// 새로 넘은 기준이 있으면 보낼 알림 목록을 돌려준다.
    pub fn check(&mut self, provider: &str, usage: &ProviderUsage) -> Vec<Alert> {
        let mut alerts = Vec::new();
        if usage.stale {
            return alerts;
        }
        for bar in &usage.bars {
            let key = format!("{provider}|{}", bar.label);
            let level = THRESHOLDS.iter().filter(|t| bar.pct >= **t).count();
            let entry = self.sent.entry(key).or_insert((bar.reset_at, 0));

            if !same_window(entry.0, bar.reset_at) {
                // 새 한도 창
                *entry = (bar.reset_at, 0);
            } else if level == 0 {
                // 리셋 시각이 없는 한도는 사용률이 내려가면 다시 알릴 수 있게 한다.
                entry.1 = 0;
            }
            entry.0 = bar.reset_at;

            if level > entry.1 {
                entry.1 = level;
                let threshold = THRESHOLDS[level - 1];
                let mut body = format!("{} 한도 {:.0}% 사용", bar.label, bar.pct);
                if let Some(r) = bar.reset_at {
                    body.push_str(&format!(" · {}", reset_in(r)));
                }
                let title = if threshold >= 95.0 {
                    format!("{provider} 사용량 거의 소진")
                } else {
                    format!("{provider} 사용량 {threshold:.0}% 초과")
                };
                alerts.push(Alert { title, body });
            }
        }
        alerts
    }
}

// ── 전달 ──────────────────────────────────────────────────────────────

/// UNNotificationPresentationOptionSound | List | Banner
const PRESENT_OPTIONS: usize = (1 << 1) | (1 << 3) | (1 << 4);

define_class!(
    // SAFETY: NSObject 는 서브클래싱 제약이 없고, Drop 을 구현하지 않는다.
    // UserNotifications 가 임의의 스레드에서 호출하므로 MainThreadOnly 가 아니다.
    #[unsafe(super(NSObject))]
    #[name = "RunCatRustNotificationDelegate"]
    struct NotificationDelegate;

    unsafe impl NSObjectProtocol for NotificationDelegate {}

    impl NotificationDelegate {
        /// 앱이 활성 상태(메뉴가 열려 있는 등)여도 배너를 띄운다.
        /// 기본 동작은 활성 앱의 알림을 화면에 표시하지 않는 것이다.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(&self, _center: &AnyObject, _notification: &AnyObject, handler: &Block<dyn Fn(usize)>) {
            handler.call((PRESENT_OPTIONS,));
        }
    }
);

impl NotificationDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

static USE_USER_NOTIFICATIONS: OnceLock<bool> = OnceLock::new();

/// 앱 시작 시 메인 스레드에서 한 번 호출. .app 이면 알림 권한을 요청한다.
pub fn init(running_from_bundle: bool) {
    // UNUserNotificationCenter 는 번들 ID 가 없으면(= .app 밖) 예외로 앱이 죽는다.
    let _ = USE_USER_NOTIFICATIONS.set(running_from_bundle);
    if !running_from_bundle {
        return;
    }
    unsafe {
        let center: Id = msg_send![class!(UNUserNotificationCenter), currentNotificationCenter];
        // delegate 는 약한 참조라 앱이 끝날 때까지 살려 둔다 (한 번만 만든다).
        let delegate = NotificationDelegate::new();
        let _: () = msg_send![&*center, setDelegate: &*delegate];
        std::mem::forget(delegate);
        let handler = RcBlock::new(|_granted: Bool, _error: *mut AnyObject| {});
        // UNAuthorizationOptionSound(1<<1) | UNAuthorizationOptionAlert(1<<2)
        let options: usize = (1 << 1) | (1 << 2);
        let _: () = msg_send![&*center, requestAuthorizationWithOptions: options, completionHandler: &*handler];
    }
}

/// 알림 보내기 (어느 스레드에서나 호출 가능).
pub fn send(alert: &Alert) {
    if *USE_USER_NOTIFICATIONS.get().unwrap_or(&false) {
        autoreleasepool(|_| unsafe { send_user_notification(alert) });
    } else {
        send_osascript(alert);
    }
}

unsafe fn send_user_notification(alert: &Alert) {
    let center: Id = msg_send![class!(UNUserNotificationCenter), currentNotificationCenter];
    let alloc: Allocated<AnyObject> = msg_send![class!(UNMutableNotificationContent), alloc];
    let content: Id = msg_send![alloc, init];
    let _: () = msg_send![&*content, setTitle: &*ns_string(&alert.title)];
    let _: () = msg_send![&*content, setBody: &*ns_string(&alert.body)];
    let sound: Option<Id> = msg_send![class!(UNNotificationSound), defaultSound];
    if let Some(sound) = sound {
        let _: () = msg_send![&*content, setSound: &*sound];
    }
    let id = format!("runcat-{}-{}", alert.title, crate::ai::time::now_unix());
    let request: Id = msg_send![
        class!(UNNotificationRequest),
        requestWithIdentifier: &*ns_string(&id),
        content: &*content,
        trigger: None::<&AnyObject>
    ];
    let done: Option<&block2::Block<dyn Fn(*mut AnyObject)>> = None;
    let _: () = msg_send![&*center, addNotificationRequest: &*request, withCompletionHandler: done];
}

/// AppleScript 문자열 리터럴용 이스케이프.
fn applescript_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn send_osascript(alert: &Alert) {
    let script = format!(
        "display notification {} with title \"RunCat\" subtitle {}",
        applescript_quote(&alert.body),
        applescript_quote(&alert.title)
    );
    let _ = crate::ai::run_command(Command::new("/usr/bin/osascript").args(["-e", &script]), Duration::from_secs(5));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::UsageBar;

    fn usage(pct: f64, reset: Option<i64>) -> ProviderUsage {
        ProviderUsage {
            bars: vec![UsageBar { label: "5h".into(), pct, reset_at: reset, extra: None }],
            ..Default::default()
        }
    }

    #[test]
    fn alerts_once_per_threshold_and_window() {
        let mut t = AlertTracker::default();
        assert_eq!(t.check("Claude", &usage(50.0, Some(1000))).len(), 0);
        assert_eq!(t.check("Claude", &usage(81.0, Some(1000))).len(), 1);
        assert_eq!(t.check("Claude", &usage(85.0, Some(1030))).len(), 0); // 같은 창, 같은 기준
        assert_eq!(t.check("Claude", &usage(96.0, Some(1000))).len(), 1); // 95% 기준
        assert_eq!(t.check("Claude", &usage(99.0, Some(1000))).len(), 0);
        // 새 창 → 다시 알림
        assert_eq!(t.check("Claude", &usage(82.0, Some(100_000))).len(), 1);
    }

    #[test]
    fn jumping_straight_to_95_sends_one_alert() {
        let mut t = AlertTracker::default();
        let a = t.check("Codex", &usage(97.0, Some(1)));
        assert_eq!(a.len(), 1);
        assert!(a[0].title.contains("거의 소진"));
    }

    #[test]
    fn stale_data_never_alerts() {
        let mut t = AlertTracker::default();
        let mut u = usage(99.0, Some(1));
        u.stale = true;
        assert!(t.check("Claude", &u).is_empty());
    }

    #[test]
    fn persisted_state_roundtrip() {
        let mut t = AlertTracker::default();
        assert_eq!(t.check("Claude", &usage(85.0, Some(5_000))).len(), 1);
        let json = t.to_json();
        // 재시작 후 같은 창 → 다시 알리지 않음
        let mut t2 = AlertTracker::from_json(json.as_bytes(), 1_000);
        assert_eq!(t2.check("Claude", &usage(86.0, Some(5_000))).len(), 0);
        assert_eq!(t2.check("Claude", &usage(96.0, Some(5_000))).len(), 1);
        // 리셋 시각이 지난 기록은 버림
        let t3 = AlertTracker::from_json(json.as_bytes(), 100_000);
        assert!(t3.sent.is_empty());
        // 깨진 파일
        assert!(AlertTracker::from_json(b"not json", 0).sent.is_empty());
    }

    #[test]
    fn quote() {
        assert_eq!(applescript_quote(r#"a"b\c"#), r#""a\"b\\c""#);
    }
}
