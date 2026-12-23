//! Windows 알림 전달: 토스트 알림.
//!
//! 설치하지 않은(포장되지 않은) 앱은 AppUserModelID 를 등록해야 토스트가 뜬다.
//! HKCU\Software\Classes\AppUserModelId\<ID> 에 표시 이름을 적어 두면 바로가기 없이도 쓸 수 있다.

use std::sync::Once;

use ::windows::core::HSTRING;
use ::windows::UI::Notifications::{NotificationSetting, ToastNotificationManager};
use tauri_winrt_notification::Toast;

use super::Alert;
use crate::i18n::t;

/// 알림 센터에 "TrayPaws" 로 보이는 앱 ID
const APP_ID: &str = "TrayPaws";

static REGISTER: Once = Once::new();

fn register_app_id() {
    let key = format!("Software\\Classes\\AppUserModelId\\{APP_ID}");
    crate::win::sys::reg_set_string(&key, "DisplayName", "TrayPaws");
}

/// 알림 보내기 (어느 스레드에서나 호출 가능).
pub fn send(alert: &Alert) {
    let _ = show(alert);
}

/// 알림을 보내고, 막혀 있거나 실패했으면 보여 줄 이유를 돌려준다.
/// 꺼져 있어도 `Show` 자체는 성공으로 돌아오므로 설정을 먼저 본다.
pub fn send_checked(alert: &Alert) -> Result<(), String> {
    REGISTER.call_once(register_app_id);
    if let Some(reason) = blocked_reason() {
        return Err(reason.into());
    }
    show(alert).map_err(|e| crate::tr!("알림을 보내지 못했습니다: {e}", "Could not send the notification: {e}"))
}

/// Windows 설정에서 알림이 꺼져 있으면 그 이유. 알 수 없으면(첫 알림 전 등) None 으로 보고 보내 본다.
fn blocked_reason() -> Option<&'static str> {
    let setting = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID)).and_then(|n| n.Setting()).ok()?;
    if setting == NotificationSetting::DisabledForApplication {
        Some(t("TrayPaws 알림이 꺼져 있습니다 (설정 → 시스템 → 알림)", "TrayPaws notifications are off (Settings → System → Notifications)"))
    } else if setting == NotificationSetting::DisabledForUser {
        Some(t("Windows 알림이 꺼져 있습니다 (설정 → 시스템 → 알림)", "Windows notifications are off (Settings → System → Notifications)"))
    } else if setting == NotificationSetting::DisabledByGroupPolicy {
        Some(t("회사 정책(그룹 정책)으로 알림이 꺼져 있습니다", "Notifications are turned off by group policy"))
    } else {
        None
    }
}

fn show(alert: &Alert) -> Result<(), tauri_winrt_notification::Error> {
    REGISTER.call_once(register_app_id);
    let mut toast = Toast::new(APP_ID).title(&alert.title).text1(&alert.body);
    // 우리가 넣은 https 주소만 연다.
    if let Some(url) = alert.url.clone().filter(|u| u.starts_with("https://")) {
        toast = toast.on_activated(move |_action| {
            crate::win::sys::open(&url);
            Ok(())
        });
    }
    toast.show()
}
