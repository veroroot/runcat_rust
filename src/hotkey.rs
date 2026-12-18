//! 전역 단축키 (⌥⌘R) 로 메뉴 열기.
//!
//! Carbon 의 RegisterEventHotKey 를 쓴다: 손쉬운 사용(접근성) 권한 없이 동작하고,
//! 이벤트는 메인 스레드 런루프로 전달된다. 다른 앱이 같은 조합을 이미 쓰고 있으면 등록에 실패한다.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr;

use objc2::msg_send;
use objc2::runtime::AnyObject;

use crate::appkit::Id;

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct EventHotKeyId {
    signature: u32,
    id: u32,
}

type EventHandler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: EventHandler,
        num_types: usize,
        list: *const EventTypeSpec,
        user_data: *mut c_void,
        out_ref: *mut *mut c_void,
    ) -> i32;
    fn RemoveEventHandler(handler_ref: *mut c_void) -> i32;
    fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        id: EventHotKeyId,
        target: *mut c_void,
        options: u32,
        out_ref: *mut *mut c_void,
    ) -> i32;
    fn UnregisterEventHotKey(hotkey_ref: *mut c_void) -> i32;
}

const K_EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
const KVK_ANSI_R: u32 = 0x0F;
const CMD_KEY: u32 = 1 << 8;
const OPTION_KEY: u32 = 1 << 11;

pub const DESCRIPTION: &str = "⌥⌘R";

thread_local! {
    /// 단축키를 누르면 클릭할 상태 항목 버튼 (메인 스레드 전용)
    static TARGET: RefCell<Option<Id>> = const { RefCell::new(None) };
}

extern "C" fn on_hotkey(_next: *mut c_void, _event: *mut c_void, _user: *mut c_void) -> i32 {
    let _ = std::panic::catch_unwind(|| {
        TARGET.with(|t| {
            if let Some(button) = t.borrow().as_ref() {
                // 상태 항목 버튼을 클릭한 것처럼 메뉴를 연다.
                let _: () = unsafe { msg_send![&**button, performClick: None::<&AnyObject>] };
            }
        })
    });
    0
}

/// 등록된 단축키. Drop 하면 해제된다.
pub struct HotKey {
    hotkey: *mut c_void,
    handler: *mut c_void,
}

impl HotKey {
    /// ⌥⌘R 을 등록한다. 다른 앱이 쓰고 있는 등의 이유로 실패하면 None.
    pub fn register(button: &Id) -> Option<Self> {
        TARGET.with(|t| *t.borrow_mut() = Some(button.clone()));
        unsafe {
            let target = GetApplicationEventTarget();
            let spec = EventTypeSpec { event_class: K_EVENT_CLASS_KEYBOARD, event_kind: K_EVENT_HOT_KEY_PRESSED };
            let mut handler = ptr::null_mut();
            if InstallEventHandler(target, on_hotkey, 1, &spec, ptr::null_mut(), &mut handler) != 0 {
                return None;
            }
            let id = EventHotKeyId { signature: u32::from_be_bytes(*b"RCat"), id: 1 };
            let mut hotkey = ptr::null_mut();
            if RegisterEventHotKey(KVK_ANSI_R, CMD_KEY | OPTION_KEY, id, target, 0, &mut hotkey) != 0 {
                RemoveEventHandler(handler);
                return None;
            }
            Some(Self { hotkey, handler })
        }
    }
}

impl Drop for HotKey {
    fn drop(&mut self) {
        unsafe {
            UnregisterEventHotKey(self.hotkey);
            RemoveEventHandler(self.handler);
        }
        TARGET.with(|t| *t.borrow_mut() = None);
    }
}
