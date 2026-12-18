//! 얇은 AppKit 래퍼. 모든 Cocoa 호출을 이 파일에 모아 둔다.
//!
//! objc2 의 `msg_send!` 로 직접 호출하므로 프레임워크 바인딩 크레이트 버전에 덜 민감하다.
//! 이 모듈의 함수는 모두 메인 스레드에서만 호출해야 한다.

#![allow(unused_unsafe)]

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, Sel};
use objc2::{class, msg_send, Encode, Encoding, RefEncode};
use objc2_foundation::{NSData, NSRange, NSString};

#[link(name = "AppKit", kind = "framework")]
extern "C" {}

pub type Id = Retained<AnyObject>;

/// CGSize / NSSize
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

unsafe impl Encode for Size {
    const ENCODING: Encoding = Encoding::Struct("CGSize", &[Encoding::Double, Encoding::Double]);
}
unsafe impl RefEncode for Size {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}

pub fn ns_string(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

// ── NSApplication ─────────────────────────────────────────────────────

pub fn shared_app() -> Id {
    unsafe { msg_send![class!(NSApplication), sharedApplication] }
}

/// Dock 아이콘 없는 메뉴바 전용 앱 (NSApplicationActivationPolicyAccessory).
pub fn set_accessory_policy(app: &AnyObject) {
    let _: bool = unsafe { msg_send![app, setActivationPolicy: 1isize] };
}

pub fn run(app: &AnyObject) {
    let _: () = unsafe { msg_send![app, run] };
}

pub fn terminate(app: &AnyObject) {
    let _: () = unsafe { msg_send![app, terminate: None::<&AnyObject>] };
}

// ── NSStatusItem ──────────────────────────────────────────────────────

pub fn new_status_item() -> Id {
    unsafe {
        let bar: Id = msg_send![class!(NSStatusBar), systemStatusBar];
        // NSVariableStatusItemLength = -1
        msg_send![&*bar, statusItemWithLength: -1.0f64]
    }
}

pub fn status_item_button(item: &AnyObject) -> Option<Id> {
    unsafe { msg_send![item, button] }
}

pub fn status_item_set_menu(item: &AnyObject, menu: &AnyObject) {
    let _: () = unsafe { msg_send![item, setMenu: menu] };
}

pub fn set_image(target: &AnyObject, image: &AnyObject) {
    let _: () = unsafe { msg_send![target, setImage: image] };
}

// ── NSImage ───────────────────────────────────────────────────────────

/// PNG 바이트로 NSImage 생성. `height` 가 주어지면 비율을 유지해 크기를 맞춘다.
pub fn image_from_png(bytes: &[u8], size: Option<Size>, keep_ratio_height: Option<f64>, template: bool) -> Option<Id> {
    let data = NSData::with_bytes(bytes);
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class!(NSImage), alloc];
        let img: Option<Id> = msg_send![alloc, initWithData: &*data];
        let img = img?;
        if let Some(h) = keep_ratio_height {
            let orig: Size = msg_send![&*img, size];
            if orig.height > 0.0 {
                let s = Size { width: h * orig.width / orig.height, height: h };
                let _: () = msg_send![&*img, setSize: s];
            }
        } else if let Some(s) = size {
            let _: () = msg_send![&*img, setSize: s];
        }
        let _: () = msg_send![&*img, setTemplate: template];
        Some(img)
    }
}

// ── NSMenu / NSMenuItem ───────────────────────────────────────────────

pub fn new_menu() -> Id {
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class!(NSMenu), alloc];
        let menu: Id = msg_send![alloc, init];
        let _: () = msg_send![&*menu, setAutoenablesItems: false];
        menu
    }
}

pub fn menu_set_delegate(menu: &AnyObject, delegate: &AnyObject) {
    let _: () = unsafe { msg_send![menu, setDelegate: delegate] };
}

pub fn menu_add(menu: &AnyObject, item: &AnyObject) {
    let _: () = unsafe { msg_send![menu, addItem: item] };
}

/// 정보 표시용 항목 (클릭 불가).
pub fn new_info_item() -> Id {
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class!(NSMenuItem), alloc];
        let item: Id = msg_send![alloc, init];
        let _: () = msg_send![&*item, setEnabled: false];
        item
    }
}

pub fn new_action_item(title: &str, action: Sel, key: &str, target: &AnyObject) -> Id {
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class!(NSMenuItem), alloc];
        let item: Id = msg_send![
            alloc,
            initWithTitle: &*ns_string(title),
            action: action,
            keyEquivalent: &*ns_string(key)
        ];
        let _: () = msg_send![&*item, setTarget: target];
        let _: () = msg_send![&*item, setEnabled: true];
        item
    }
}

pub fn separator() -> Id {
    unsafe { msg_send![class!(NSMenuItem), separatorItem] }
}

pub fn set_hidden(item: &AnyObject, hidden: bool) {
    let _: () = unsafe { msg_send![item, setHidden: hidden] };
}

pub fn set_attributed_title(item: &AnyObject, title: &AnyObject) {
    let _: () = unsafe { msg_send![item, setAttributedTitle: title] };
}

// ── NSColor / NSFont ──────────────────────────────────────────────────

pub fn rgb(r: f64, g: f64, b: f64) -> Id {
    unsafe { msg_send![class!(NSColor), colorWithRed: r, green: g, blue: b, alpha: 1.0f64] }
}

pub fn rgb8((r, g, b): (u8, u8, u8)) -> Id {
    rgb(r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0)
}

/// 라이트/다크 모드에 맞춰 자동으로 바뀌는 기본 글자색.
pub fn label_color() -> Id {
    unsafe { msg_send![class!(NSColor), labelColor] }
}

pub fn secondary_label_color() -> Id {
    unsafe { msg_send![class!(NSColor), secondaryLabelColor] }
}

pub fn mono_font(size: f64, bold: bool) -> Id {
    unsafe {
        let name = ns_string(if bold { "Menlo-Bold" } else { "Menlo-Regular" });
        let f: Option<Id> = msg_send![class!(NSFont), fontWithName: &*name, size: size];
        match f {
            Some(f) => f,
            None => {
                // NSFontWeightBold ≈ 0.4, NSFontWeightRegular = 0.0
                let weight = if bold { 0.4f64 } else { 0.0f64 };
                msg_send![class!(NSFont), monospacedSystemFontOfSize: size, weight: weight]
            }
        }
    }
}

pub fn system_font(size: f64, bold: bool) -> Id {
    unsafe {
        if bold {
            msg_send![class!(NSFont), boldSystemFontOfSize: size]
        } else {
            msg_send![class!(NSFont), systemFontOfSize: size]
        }
    }
}

// ── NSAttributedString ────────────────────────────────────────────────

/// 구간별 색상이 다른 속성 문자열 생성.
/// `segments`: (텍스트, 색상 None=기본색)
pub fn attributed(segments: &[(&str, Option<&AnyObject>)], font: &AnyObject, base_color: &AnyObject) -> Id {
    let full: String = segments.iter().map(|(t, _)| *t).collect();
    let total = full.encode_utf16().count();
    let font_key = ns_string("NSFont"); // NSFontAttributeName
    let color_key = ns_string("NSColor"); // NSForegroundColorAttributeName
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class!(NSMutableAttributedString), alloc];
        let s: Id = msg_send![alloc, initWithString: &*ns_string(&full)];
        let all = NSRange::new(0, total);
        let _: () = msg_send![&*s, addAttribute: &*font_key, value: font, range: all];
        let _: () = msg_send![&*s, addAttribute: &*color_key, value: base_color, range: all];
        let mut pos = 0usize;
        for (text, color) in segments {
            // NSString 범위는 UTF-16 단위
            let len = text.encode_utf16().count();
            if let Some(c) = color {
                if len > 0 {
                    let _: () = msg_send![&*s, addAttribute: &*color_key, value: *c, range: NSRange::new(pos, len)];
                }
            }
            pos += len;
        }
        s
    }
}

// ── NSTimer / NSRunLoop / Notifications ───────────────────────────────

pub const DEFAULT_MODE: &str = "kCFRunLoopDefaultMode"; // NSDefaultRunLoopMode
pub const COMMON_MODES: &str = "kCFRunLoopCommonModes"; // NSRunLoopCommonModes

/// 타이머를 만들어 현재 런루프의 지정 모드에 등록한다.
pub fn add_timer(interval: f64, target: &AnyObject, selector: Sel, repeats: bool, mode: &str) -> Id {
    unsafe {
        let timer: Id = msg_send![
            class!(NSTimer),
            timerWithTimeInterval: interval,
            target: target,
            selector: selector,
            userInfo: None::<&AnyObject>,
            repeats: repeats
        ];
        // 약간의 오차 허용으로 OS 가 타이머를 묶어서 깨울 수 있게 한다 (전력 절감).
        let _: () = msg_send![&*timer, setTolerance: interval * 0.1];
        let run_loop: Id = msg_send![class!(NSRunLoop), currentRunLoop];
        let _: () = msg_send![&*run_loop, addTimer: &*timer, forMode: &*ns_string(mode)];
        timer
    }
}

pub fn invalidate_timer(timer: &AnyObject) {
    let _: () = unsafe { msg_send![timer, invalidate] };
}

/// NSWorkspace 알림(화면 꺼짐/켜짐, 절전/복귀) 구독.
pub fn observe_workspace(target: &AnyObject, selector: Sel, name: &str) {
    unsafe {
        let ws: Id = msg_send![class!(NSWorkspace), sharedWorkspace];
        let nc: Id = msg_send![&*ws, notificationCenter];
        let _: () = msg_send![
            &*nc,
            addObserver: target,
            selector: selector,
            name: &*ns_string(name),
            object: None::<&AnyObject>
        ];
    }
}
