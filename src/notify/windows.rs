//! Windows 알림 전달: 토스트 알림.
//!
//! 설치하지 않은(포장되지 않은) 앱은 AppUserModelID 를 등록해야 토스트가 뜬다.
//! HKCU\Software\Classes\AppUserModelId\<ID> 에 표시 이름을 적어 두면 바로가기 없이도 쓸 수 있다.

use std::sync::Once;

use tauri_winrt_notification::Toast;

use super::Alert;

/// 알림 센터에 "RunCat" 으로 보이는 앱 ID
const APP_ID: &str = "RunCat.Rust";

static REGISTER: Once = Once::new();

fn register_app_id() {
    let key = format!("Software\\Classes\\AppUserModelId\\{APP_ID}");
    crate::win::sys::reg_set_string(&key, "DisplayName", "RunCat");
}

/// 알림 보내기 (어느 스레드에서나 호출 가능).
pub fn send(alert: &Alert) {
    REGISTER.call_once(register_app_id);
    let mut toast = Toast::new(APP_ID).title(&alert.title).text1(&alert.body);
    // 우리가 넣은 https 주소만 연다.
    if let Some(url) = alert.url.clone().filter(|u| u.starts_with("https://")) {
        toast = toast.on_activated(move |_action| {
            crate::win::sys::open(&url);
            Ok(())
        });
    }
    let _ = toast.show();
}
