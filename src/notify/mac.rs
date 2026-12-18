//! macOS 알림 전달: RunCat.app 으로 실행하면 UserNotifications, 그 외(cargo run)에는 osascript.

use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use block2::{Block, RcBlock};
use objc2::rc::{autoreleasepool, Allocated, Retained};
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol};
use objc2::{class, define_class, msg_send, AllocAnyThread};
use objc2_foundation::NSString;

use super::Alert;
use crate::appkit::{ns_string, Id};

#[link(name = "UserNotifications", kind = "framework")]
extern "C" {}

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
    #[test]
    fn quote() {
        assert_eq!(super::applescript_quote(r#"a"b\c"#), r#""a\"b\\c""#);
    }
}
