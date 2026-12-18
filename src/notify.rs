//! AI 사용량 경고 알림.
//!
//! - 한도 막대(예: Claude 5h)가 설정한 기준(기본 80%, 95%)을 처음 넘을 때 한 번씩 알린다.
//! - 알림을 누르면 해당 서비스의 사용량 페이지를 연다.
//! - CPU 고온 · 배터리 부족 알림도 같은 경로로 보낸다 (`SystemAlerts`).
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
use objc2_foundation::NSString;

use crate::ai::time::reset_in;
use crate::appkit::{ns_string, Id};
use crate::state::ProviderUsage;

#[link(name = "UserNotifications", kind = "framework")]
extern "C" {}

/// 사용량 경고 기준 선택지: (메뉴 제목, 기준 %). 0번이 기본값.
pub const ALERT_PRESETS: [(&str, &[f64]); 4] = [
    ("80% · 95%", &[80.0, 95.0]),
    ("70% · 90%", &[70.0, 90.0]),
    ("50% · 80% · 95%", &[50.0, 80.0, 95.0]),
    ("95%", &[95.0]),
];

/// 메뉴 · 설정 창에 보일 기준 이름 ("80% · 95% (기본)", "95% 만" 등)
pub fn preset_label(idx: usize) -> String {
    let base = ALERT_PRESETS.get(idx).map_or("", |p| p.0);
    let single = ALERT_PRESETS.get(idx).is_some_and(|p| p.1.len() == 1);
    match (idx, single, crate::i18n::ko()) {
        (0, _, true) => format!("{base} (기본)"),
        (0, _, false) => format!("{base} (default)"),
        (_, true, true) => format!("{base} 만"),
        (_, true, false) => format!("{base} only"),
        _ => base.to_string(),
    }
}

pub fn preset_thresholds(idx: usize) -> &'static [f64] {
    ALERT_PRESETS.get(idx).unwrap_or(&ALERT_PRESETS[0]).1
}

/// 같은 창으로 볼 리셋 시각 오차 (서비스가 초 단위로 흔들리는 경우 대비)
const RESET_TOLERANCE_SECS: i64 = 10 * 60;

#[derive(Default)]
pub struct AlertTracker {
    /// "Claude|5h" → (리셋 시각, 이미 알린 가장 높은 기준 %; 0 = 아직 없음)
    sent: HashMap<String, (Option<i64>, f64)>,
}

pub struct Alert {
    pub title: String,
    pub body: String,
    /// 알림을 누르면 열 주소
    pub url: Option<String>,
}

/// 서비스별 사용량 확인 페이지 (알림 클릭 시)
pub fn usage_url(provider: &str) -> Option<&'static str> {
    match provider {
        "Claude" => Some("https://claude.ai/settings/usage"),
        "Codex" => Some("https://chatgpt.com/codex/settings/usage"),
        "Cursor" => Some("https://cursor.com/dashboard?tab=usage"),
        _ => None,
    }
}

pub(crate) fn same_window(a: Option<i64>, b: Option<i64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() <= RESET_TOLERANCE_SECS,
        (None, None) => true,
        _ => false,
    }
}

/// ~/Library/Application Support/RunCat-Rust/<name>
pub fn support_path(name: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/RunCat-Rust").join(name))
}

impl AlertTracker {
    /// 저장된 알림 기록을 읽는다 (없거나 깨졌으면 빈 기록).
    pub fn load() -> Self {
        let Some(path) = support_path("alerts.json") else { return Self::default() };
        let Ok(bytes) = std::fs::read(&path) else { return Self::default() };
        Self::from_json(&bytes, crate::ai::time::now_unix())
    }

    fn from_json(bytes: &[u8], now: i64) -> Self {
        let mut sent = HashMap::new();
        if let Ok(serde_json::Value::Object(map)) = serde_json::from_slice::<serde_json::Value>(bytes) {
            for (key, v) in map {
                let reset = v.get("reset_at").and_then(|r| r.as_i64());
                let alerted = match v.get("alerted").and_then(|a| a.as_f64()) {
                    Some(a) => a,
                    // 이전 버전 형식: 넘은 기준 개수 (80 / 95 고정)
                    None => match v.get("level").and_then(|l| l.as_u64()) {
                        Some(1) => 80.0,
                        Some(n) if n >= 2 => 95.0,
                        _ => 0.0,
                    },
                };
                // 리셋 시각이 지난 기록은 더 이상 의미가 없다.
                if reset.is_some_and(|r| r + RESET_TOLERANCE_SECS > now) && alerted > 0.0 {
                    sent.insert(key, (reset, alerted));
                }
            }
        }
        Self { sent }
    }

    fn to_json(&self) -> String {
        let map: serde_json::Map<String, serde_json::Value> = self
            .sent
            .iter()
            .filter(|(_, (reset, alerted))| reset.is_some() && *alerted > 0.0)
            .map(|(k, (reset, alerted))| (k.clone(), serde_json::json!({ "reset_at": reset, "alerted": alerted })))
            .collect();
        serde_json::Value::Object(map).to_string()
    }

    /// 기록 저장 (실패해도 무시: 최악의 경우 재시작 후 한 번 더 알림).
    pub fn save(&self) {
        let Some(path) = support_path("alerts.json") else { return };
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
    /// 여러 기준을 한꺼번에 넘으면 가장 높은 기준 하나만 알린다.
    pub fn check(&mut self, provider: &str, usage: &ProviderUsage, thresholds: &[f64]) -> Vec<Alert> {
        let mut alerts = Vec::new();
        if usage.stale {
            return alerts;
        }
        for bar in &usage.bars {
            let key = format!("{provider}|{}", bar.label);
            let crossed = thresholds.iter().copied().filter(|t| bar.pct >= *t).reduce(f64::max);
            let entry = self.sent.entry(key).or_insert((bar.reset_at, 0.0));

            if !same_window(entry.0, bar.reset_at) {
                // 새 한도 창
                *entry = (bar.reset_at, 0.0);
            } else if crossed.is_none() {
                // 리셋 시각이 없는 한도는 사용률이 내려가면 다시 알릴 수 있게 한다.
                // (기준을 바꿔 더 높아진 경우에도 다시 알릴 수 있게 된다)
                entry.1 = 0.0;
            }
            entry.0 = bar.reset_at;

            if let Some(threshold) = crossed.filter(|t| *t > entry.1) {
                entry.1 = threshold;
                let mut body = (if crate::i18n::ko() { format!("{} 한도 {:.0}% 사용", bar.label, bar.pct) } else { format!("{} limit {:.0}% used", bar.label, bar.pct) });
                if let Some(r) = bar.reset_at {
                    body.push_str(&format!(" · {}", reset_in(r)));
                }
                let title = if threshold >= 95.0 {
                    (if crate::i18n::ko() { format!("{provider} 사용량 거의 소진") } else { format!("{provider} usage almost exhausted") })
                } else {
                    (if crate::i18n::ko() { format!("{provider} 사용량 {threshold:.0}% 초과") } else { format!("{provider} usage over {threshold:.0}%") })
                };
                alerts.push(Alert { title, body, url: usage_url(provider).map(str::to_string) });
            }
        }
        alerts
    }
}

// ── 고온 · 배터리 부족 ────────────────────────────────────────────────

/// 배터리 경고 기준 (%, 높은 것부터)
const BATTERY_THRESHOLDS: [f64; 2] = [20.0, 10.0];
/// 이 이상으로 충전되면 다음 방전 때 다시 알린다
const BATTERY_REARM: f64 = 25.0;
/// CPU 온도가 이 이상으로 계속 유지되면 알린다 (°C). Apple Silicon 은 부하 시 90°C 대가 흔하다.
pub const HOT_TEMP: f64 = 100.0;
const HOT_SUSTAIN_SECS: i64 = 3 * 60;
const HOT_COOLDOWN_SECS: i64 = 60 * 60;

#[derive(Default)]
pub struct SystemAlerts {
    /// 이번 방전에서 이미 알린 가장 낮은 배터리 기준
    battery_alerted: Option<f64>,
    /// 고온이 시작된 시각 (중간에 한 번이라도 내려가면 초기화)
    hot_since: Option<i64>,
    hot_alerted_at: Option<i64>,
}

impl SystemAlerts {
    pub fn check_battery(&mut self, pct: f64, plugged: bool) -> Option<Alert> {
        if plugged || pct > BATTERY_REARM {
            self.battery_alerted = None;
            return None;
        }
        let crossed = BATTERY_THRESHOLDS.iter().copied().filter(|t| pct <= *t).reduce(f64::min)?;
        if self.battery_alerted.is_some_and(|a| crossed >= a) {
            return None;
        }
        self.battery_alerted = Some(crossed);
        Some(Alert {
            title: (if crate::i18n::ko() { format!("배터리 {pct:.0}% 남음") } else { format!("Battery {pct:.0}% left") }),
            body: crate::i18n::t("전원 어댑터를 연결하세요.", "Connect the power adapter.").into(),
            url: None,
        })
    }

    /// `now`: unix 초
    pub fn check_temp(&mut self, cpu_temp: f64, now: i64) -> Option<Alert> {
        if cpu_temp < HOT_TEMP {
            self.hot_since = None;
            return None;
        }
        let since = *self.hot_since.get_or_insert(now);
        if now - since < HOT_SUSTAIN_SECS || self.hot_alerted_at.is_some_and(|a| now - a < HOT_COOLDOWN_SECS) {
            return None;
        }
        self.hot_alerted_at = Some(now);
        Some(Alert {
            title: (if crate::i18n::ko() { format!("CPU 온도 높음 ({cpu_temp:.0}°C)") } else { format!("CPU temperature high ({cpu_temp:.0}°C)") }),
            body: (if crate::i18n::ko() { format!("{}분 넘게 {HOT_TEMP:.0}°C 이상입니다. 무거운 작업을 확인해 보세요.", HOT_SUSTAIN_SECS / 60) } else { format!("Above {HOT_TEMP:.0}°C for over {} minutes. Check for heavy workloads.", HOT_SUSTAIN_SECS / 60) }),
            url: None,
        })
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

        /// 알림을 누르면 userInfo 의 주소(서비스 사용량 페이지)를 연다.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(&self, _center: &AnyObject, response: &AnyObject, handler: &Block<dyn Fn()>) {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { open_url_from_response(response) }));
            handler.call(());
        }
    }
);

unsafe fn open_url_from_response(response: &AnyObject) {
    let notification: Option<Id> = msg_send![response, notification];
    let Some(notification) = notification else { return };
    let request: Id = msg_send![&*notification, request];
    let content: Id = msg_send![&*request, content];
    let info: Option<Id> = msg_send![&*content, userInfo];
    let Some(info) = info else { return };
    let url: Option<Retained<NSString>> = msg_send![&*info, objectForKey: &*ns_string("url")];
    if let Some(url) = url {
        let url = url.to_string();
        // 우리가 넣은 https 주소만 연다.
        if url.starts_with("https://") {
            crate::appkit::open_url(&url);
        }
    }
}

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
    if let Some(url) = &alert.url {
        let info: Id = msg_send![
            class!(NSDictionary),
            dictionaryWithObject: &*ns_string(url),
            forKey: &*ns_string("url")
        ];
        let _: () = msg_send![&*content, setUserInfo: &*info];
    }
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

    const DEF: &[f64] = &[80.0, 95.0];

    fn usage(pct: f64, reset: Option<i64>) -> ProviderUsage {
        ProviderUsage {
            bars: vec![UsageBar { label: "5h".into(), pct, reset_at: reset, extra: None }],
            ..Default::default()
        }
    }

    #[test]
    fn alerts_once_per_threshold_and_window() {
        let mut t = AlertTracker::default();
        assert_eq!(t.check("Claude", &usage(50.0, Some(1000)), DEF).len(), 0);
        assert_eq!(t.check("Claude", &usage(81.0, Some(1000)), DEF).len(), 1);
        assert_eq!(t.check("Claude", &usage(85.0, Some(1030)), DEF).len(), 0); // 같은 창, 같은 기준
        assert_eq!(t.check("Claude", &usage(96.0, Some(1000)), DEF).len(), 1); // 95% 기준
        assert_eq!(t.check("Claude", &usage(99.0, Some(1000)), DEF).len(), 0);
        // 새 창 → 다시 알림
        assert_eq!(t.check("Claude", &usage(82.0, Some(100_000)), DEF).len(), 1);
    }

    #[test]
    fn jumping_straight_to_95_sends_one_alert_with_url() {
        let mut t = AlertTracker::default();
        let a = t.check("Codex", &usage(97.0, Some(1)), DEF);
        assert_eq!(a.len(), 1);
        assert!(a[0].title.contains("거의 소진"));
        assert!(a[0].url.as_deref().unwrap().starts_with("https://"));
    }

    #[test]
    fn other_presets() {
        let mut t = AlertTracker::default();
        let three = preset_thresholds(2);
        assert_eq!(t.check("Claude", &usage(55.0, Some(1)), three).len(), 1);
        assert_eq!(t.check("Claude", &usage(85.0, Some(1)), three).len(), 1);
        // 기준을 "95% 만"으로 바꿔도 이미 알린 80% 보다 높을 때만 알림
        assert_eq!(t.check("Claude", &usage(90.0, Some(1)), preset_thresholds(3)).len(), 0);
        assert_eq!(t.check("Claude", &usage(96.0, Some(1)), preset_thresholds(3)).len(), 1);
        // 잘못된 번호 → 기본값
        assert_eq!(preset_thresholds(99), DEF);
    }

    #[test]
    fn stale_data_never_alerts() {
        let mut t = AlertTracker::default();
        let mut u = usage(99.0, Some(1));
        u.stale = true;
        assert!(t.check("Claude", &u, DEF).is_empty());
    }

    #[test]
    fn persisted_state_roundtrip() {
        let mut t = AlertTracker::default();
        assert_eq!(t.check("Claude", &usage(85.0, Some(5_000)), DEF).len(), 1);
        let json = t.to_json();
        // 재시작 후 같은 창 → 다시 알리지 않음
        let mut t2 = AlertTracker::from_json(json.as_bytes(), 1_000);
        assert_eq!(t2.check("Claude", &usage(86.0, Some(5_000)), DEF).len(), 0);
        assert_eq!(t2.check("Claude", &usage(96.0, Some(5_000)), DEF).len(), 1);
        // 리셋 시각이 지난 기록은 버림
        let t3 = AlertTracker::from_json(json.as_bytes(), 100_000);
        assert!(t3.sent.is_empty());
        // 깨진 파일
        assert!(AlertTracker::from_json(b"not json", 0).sent.is_empty());
        // 이전 버전 형식 (level)
        let old = AlertTracker::from_json(br#"{"Claude|5h":{"reset_at":5000,"level":1}}"#, 0);
        assert_eq!(old.sent.get("Claude|5h").map(|e| e.1), Some(80.0));
    }

    #[test]
    fn battery_alerts_once_per_discharge() {
        let mut s = SystemAlerts::default();
        assert!(s.check_battery(30.0, false).is_none());
        assert!(s.check_battery(19.0, false).is_some());
        assert!(s.check_battery(18.0, false).is_none());
        assert!(s.check_battery(9.0, false).is_some());
        assert!(s.check_battery(8.0, false).is_none());
        // 충전 → 다시 방전되면 다시 알림
        assert!(s.check_battery(8.0, true).is_none());
        assert!(s.check_battery(15.0, false).is_some());
    }

    #[test]
    fn temperature_needs_sustain_and_cooldown() {
        let mut s = SystemAlerts::default();
        assert!(s.check_temp(101.0, 0).is_none());
        assert!(s.check_temp(101.0, 100).is_none());
        assert!(s.check_temp(90.0, 150).is_none()); // 내려감 → 초기화
        assert!(s.check_temp(101.0, 200).is_none());
        assert!(s.check_temp(101.0, 200 + HOT_SUSTAIN_SECS).is_some());
        assert!(s.check_temp(101.0, 300 + HOT_SUSTAIN_SECS).is_none()); // 쿨다운
        assert!(s.check_temp(101.0, 200 + HOT_SUSTAIN_SECS + HOT_COOLDOWN_SECS).is_some());
    }

    #[test]
    fn quote() {
        assert_eq!(applescript_quote(r#"a"b\c"#), r#""a\"b\\c""#);
    }
}
