//! 메뉴 · 알림 문구 언어 (한국어 / 영어).
//!
//! 기본은 OS 의 첫 번째 선호 언어(Windows 는 표시 언어)가 한국어면 한국어, 아니면 영어.
//! 설정 창에서 고정할 수 있다 (`language` = "ko" / "en", 없으면 자동). 바꾸면 재시작 후 적용.

use std::sync::OnceLock;


/// 언어에 맞는 format!: `tr!("{n}개", "{n} items")`, 인자는 두 문구가 함께 쓴다.
#[macro_export]
macro_rules! tr {
    ($ko:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::ko() {
            format!($ko $(, $arg)*)
        } else {
            format!($en $(, $arg)*)
        }
    };
}

pub const KEY_LANGUAGE: &str = "language";

static KOREAN: OnceLock<bool> = OnceLock::new();

/// 시작 시 한 번 (메인 스레드에서) 호출해 언어를 정한다.
pub fn init() {
    let _ = KOREAN.set(detect());
}

fn detect() -> bool {
    match saved_language().as_deref() {
        Some("ko") => return true,
        Some("en") => return false,
        _ => {}
    }
    system_is_korean()
}

#[cfg(target_os = "macos")]
fn saved_language() -> Option<String> {
    crate::appkit::defaults_string(KEY_LANGUAGE)
}

#[cfg(windows)]
fn saved_language() -> Option<String> {
    crate::win::prefs::get_string(KEY_LANGUAGE)
}

#[cfg(target_os = "macos")]
fn system_is_korean() -> bool {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    unsafe {
        let langs: Option<Retained<AnyObject>> = msg_send![class!(NSLocale), preferredLanguages];
        let Some(langs) = langs else { return false };
        let first: Option<Retained<NSString>> = msg_send![&*langs, firstObject];
        first.is_some_and(|l| l.to_string().starts_with("ko"))
    }
}

#[cfg(windows)]
fn system_is_korean() -> bool {
    // LANGID 의 하위 10비트가 주 언어. LANG_KOREAN = 0x12
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    id & 0x3ff == 0x12
}

/// 한국어로 표시하는지.
pub fn ko() -> bool {
    // 테스트는 한국어 문구를 기준으로 쓴다 (실행하는 Mac 의 언어와 무관하게).
    if cfg!(test) {
        return true;
    }
    *KOREAN.get_or_init(detect)
}

/// 고정 문구 고르기.
pub fn t(ko_text: &'static str, en_text: &'static str) -> &'static str {
    if ko() {
        ko_text
    } else {
        en_text
    }
}
