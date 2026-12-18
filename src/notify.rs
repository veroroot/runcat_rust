//! AI 사용량 경고 알림.
//!
//! - 한도 막대(예: Claude 5h)가 80%, 95% 를 처음 넘을 때 한 번씩 알린다.
//! - 리셋 시각이 바뀌면(새 창) 다시 알릴 수 있게 초기화한다.
//! - RunCat.app 으로 실행하면 UserNotifications 로, 그 외(cargo run)에는 osascript 로 보낸다.

use std::collections::HashMap;
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::{autoreleasepool, Allocated};
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send};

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

impl AlertTracker {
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
    fn quote() {
        assert_eq!(applescript_quote(r#"a"b\c"#), r#""a\"b\\c""#);
    }
}
