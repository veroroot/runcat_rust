//! 얇은 AppKit 래퍼. 모든 Cocoa 호출을 이 파일에 모아 둔다.
//!
//! objc2 의 `msg_send!` 로 직접 호출하므로 프레임워크 바인딩 크레이트 버전에 덜 민감하다.
//! 이 모듈의 함수는 모두 메인 스레드에서만 호출해야 한다.

#![allow(unused_unsafe)]

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{class, msg_send, Encode, Encoding, RefEncode};
use objc2_foundation::{NSData, NSRange, NSString};

#[link(name = "AppKit", kind = "framework")]
extern "C" {}

// SMAppService (로그인 항목). 클래스는 macOS 13+ 에만 있어 런타임에 확인한다.
#[link(name = "ServiceManagement", kind = "framework")]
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

pub fn set_title(item: &AnyObject, title: &str) {
    let _: () = unsafe { msg_send![item, setTitle: &*ns_string(title)] };
}

pub fn set_enabled(item: &AnyObject, enabled: bool) {
    let _: () = unsafe { msg_send![item, setEnabled: enabled] };
}

/// 메뉴 항목 체크 표시 (NSControlStateValueOn = 1, Off = 0).
pub fn set_checked(item: &AnyObject, on: bool) {
    let _: () = unsafe { msg_send![item, setState: if on { 1isize } else { 0isize }] };
}

pub fn set_action(item: &AnyObject, action: Sel, target: &AnyObject) {
    unsafe {
        let _: () = msg_send![item, setAction: action];
        let _: () = msg_send![item, setTarget: target];
    }
}

/// 경고창을 띄우고 닫힐 때까지 기다린다.
pub fn show_alert(app: &AnyObject, message: &str, info: &str) {
    unsafe {
        let _: () = msg_send![app, activateIgnoringOtherApps: true];
        let alloc: Allocated<AnyObject> = msg_send![class!(NSAlert), alloc];
        let alert: Id = msg_send![alloc, init];
        let _: () = msg_send![&*alert, setMessageText: &*ns_string(message)];
        let _: () = msg_send![&*alert, setInformativeText: &*ns_string(info)];
        let _: isize = msg_send![&*alert, runModal];
    }
}

/// 실행 파일이 .app 번들 안에서 실행 중인지.
pub fn running_from_app_bundle() -> bool {
    unsafe {
        let bundle: Option<Id> = msg_send![class!(NSBundle), mainBundle];
        let Some(bundle) = bundle else { return false };
        let path: Option<Retained<NSString>> = msg_send![&*bundle, bundlePath];
        path.is_some_and(|p| p.to_string().ends_with(".app"))
    }
}

// ── 로그인 시 자동 실행 (SMAppService.mainAppService, macOS 13+) ─────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginItemStatus {
    /// macOS 12 이하 (SMAppService 없음)
    Unsupported,
    NotRegistered,
    Enabled,
    /// 등록됐지만 시스템 설정 > 로그인 항목에서 사용자가 허용해야 함
    RequiresApproval,
    NotFound,
}

fn sm_app_service_class() -> Option<&'static AnyClass> {
    AnyClass::get(c"SMAppService")
}

fn main_app_service() -> Option<Id> {
    let cls = sm_app_service_class()?;
    unsafe { msg_send![cls, mainAppService] }
}

pub fn login_item_status() -> LoginItemStatus {
    let Some(svc) = main_app_service() else { return LoginItemStatus::Unsupported };
    let status: isize = unsafe { msg_send![&*svc, status] };
    match status {
        1 => LoginItemStatus::Enabled,
        2 => LoginItemStatus::RequiresApproval,
        3 => LoginItemStatus::NotFound,
        _ => LoginItemStatus::NotRegistered,
    }
}

/// 등록/해제. 성공하면 true.
pub fn set_login_item(enabled: bool) -> bool {
    let Some(svc) = main_app_service() else { return false };
    // NSError** 자리에 NULL 을 넘긴다 (오류 객체는 쓰지 않음).
    let no_error = std::ptr::null_mut::<*mut AnyObject>();
    unsafe {
        if enabled {
            msg_send![&*svc, registerAndReturnError: no_error]
        } else {
            msg_send![&*svc, unregisterAndReturnError: no_error]
        }
    }
}

/// 시스템 설정 > 일반 > 로그인 항목 열기.
pub fn open_login_items_settings() {
    if let Some(cls) = sm_app_service_class() {
        let _: () = unsafe { msg_send![cls, openSystemSettingsLoginItems] };
    }
}

// ── 기하 타입 / CoreGraphics ──────────────────────────────────────────

/// CGPoint
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

unsafe impl Encode for Point {
    const ENCODING: Encoding = Encoding::Struct("CGPoint", &[Encoding::Double, Encoding::Double]);
}
unsafe impl RefEncode for Point {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}

/// CGRect
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub origin: Point,
    pub size: Size,
}

unsafe impl Encode for Rect {
    const ENCODING: Encoding = Encoding::Struct("CGRect", &[Point::ENCODING, Size::ENCODING]);
}
unsafe impl RefEncode for Rect {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}

/// 불투명 CGColor (CGColorRef = *const CGColor)
#[repr(C)]
pub struct CGColor {
    _private: [u8; 0],
}

unsafe impl RefEncode for CGColor {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGColor", &[]));
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGColorCreateSRGB(r: f64, g: f64, b: f64, a: f64) -> *const CGColor;
    fn CGColorRelease(color: *const CGColor);
}

#[link(name = "QuartzCore", kind = "framework")]
extern "C" {
    fn CACurrentMediaTime() -> f64;
}

/// 소유권을 가진 CGColor.
pub struct OwnedCGColor(*const CGColor);

impl OwnedCGColor {
    pub fn srgb(r: f64, g: f64, b: f64, a: f64) -> Self {
        Self(unsafe { CGColorCreateSRGB(r, g, b, a) })
    }
}

impl Drop for OwnedCGColor {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CGColorRelease(self.0) }
        }
    }
}

// ── Core Animation ────────────────────────────────────────────────────

pub fn ca_layer() -> Id {
    unsafe { msg_send![class!(CALayer), layer] }
}

/// 암묵적 애니메이션 없이 레이어 속성을 바꾼다.
pub fn ca_without_actions(f: impl FnOnce()) {
    unsafe {
        let _: () = msg_send![class!(CATransaction), begin];
        let _: () = msg_send![class!(CATransaction), setDisableActions: true];
    }
    f();
    unsafe {
        let _: () = msg_send![class!(CATransaction), commit];
    }
}

pub fn layer_set_frame(layer: &AnyObject, frame: Rect) {
    let _: () = unsafe { msg_send![layer, setFrame: frame] };
}

pub fn layer_set_background(layer: &AnyObject, color: &OwnedCGColor) {
    let _: () = unsafe { msg_send![layer, setBackgroundColor: color.0] };
}

pub fn layer_set_contents_scale(layer: &AnyObject, scale: f64) {
    let _: () = unsafe { msg_send![layer, setContentsScale: scale] };
}

pub fn layer_set_mask(layer: &AnyObject, mask: &AnyObject) {
    let _: () = unsafe { msg_send![layer, setMask: mask] };
}

pub fn layer_add_sublayer(parent: &AnyObject, child: &AnyObject) {
    let _: () = unsafe { msg_send![parent, addSublayer: child] };
}

pub fn layer_remove_from_superlayer(layer: &AnyObject) {
    let _: () = unsafe { msg_send![layer, removeFromSuperlayer] };
}

pub fn layer_remove_all_animations(layer: &AnyObject) {
    let _: () = unsafe { msg_send![layer, removeAllAnimations] };
}

/// 이미지들을 일정 간격으로 번갈아 보여주는 무한 반복 키프레임 애니메이션을 붙인다.
pub fn layer_add_frame_animation(layer: &AnyObject, images: &[Id], duration: f64) {
    unsafe {
        let values: Id = msg_send![class!(NSMutableArray), array];
        for img in images {
            let _: () = msg_send![&*values, addObject: &**img];
        }
        let anim: Id = msg_send![class!(CAKeyframeAnimation), animationWithKeyPath: &*ns_string("contents")];
        let _: () = msg_send![&*anim, setValues: &*values];
        let _: () = msg_send![&*anim, setCalculationMode: &*ns_string("discrete")];
        let _: () = msg_send![&*anim, setDuration: duration];
        let _: () = msg_send![&*anim, setRepeatCount: f32::INFINITY];
        let _: () = msg_send![&*anim, setRemovedOnCompletion: false];
        let _: () = msg_send![layer, addAnimation: &*anim, forKey: &*ns_string("running")];
    }
}

/// 진행 중인 애니메이션을 끊김 없이 다른 속도로 (0 이면 정지).
pub fn layer_set_speed(layer: &AnyObject, speed: f32) {
    unsafe {
        let now = CACurrentMediaTime();
        let local: f64 = msg_send![layer, convertTime: now, fromLayer: None::<&AnyObject>];
        let _: () = msg_send![layer, setTimeOffset: local];
        let _: () = msg_send![layer, setBeginTime: now];
        let _: () = msg_send![layer, setSpeed: speed];
    }
}

// ── NSView / NSScreen / 외형 ───────────────────────────────────────────

pub fn view_layer(view: &AnyObject) -> Option<Id> {
    unsafe {
        let _: () = msg_send![view, setWantsLayer: true];
        msg_send![view, layer]
    }
}

pub fn view_bounds(view: &AnyObject) -> Rect {
    unsafe { msg_send![view, bounds] }
}

/// 이 뷰(메뉴 막대)가 어두운 외형인지.
pub fn is_dark_appearance(view: &AnyObject) -> bool {
    unsafe {
        let appearance: Option<Id> = msg_send![view, effectiveAppearance];
        let Some(appearance) = appearance else { return false };
        let names: Id = msg_send![class!(NSMutableArray), array];
        let aqua = ns_string("NSAppearanceNameAqua");
        let dark = ns_string("NSAppearanceNameDarkAqua");
        let _: () = msg_send![&*names, addObject: &*aqua];
        let _: () = msg_send![&*names, addObject: &*dark];
        let best: Option<Retained<NSString>> = msg_send![&*appearance, bestMatchFromAppearancesWithNames: &*names];
        best.is_some_and(|b| b.to_string() == "NSAppearanceNameDarkAqua")
    }
}

pub fn screen_count() -> usize {
    unsafe {
        let screens: Option<Id> = msg_send![class!(NSScreen), screens];
        match screens {
            Some(s) => msg_send![&*s, count],
            None => 1,
        }
    }
}

/// 내용 없는(투명) 이미지. 상태 항목의 폭을 확보하는 데 쓴다.
pub fn blank_image(size: Size) -> Id {
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class!(NSImage), alloc];
        let img: Id = msg_send![alloc, initWithSize: size];
        let _: () = msg_send![&*img, setTemplate: true];
        img
    }
}

pub fn image_size(img: &AnyObject) -> Size {
    unsafe { msg_send![img, size] }
}

/// SF Symbol 이미지 (없는 심볼이면 None — 구버전 macOS).
pub fn symbol(name: &str) -> Option<Id> {
    unsafe {
        let img: Option<Id> = msg_send![
            class!(NSImage),
            imageWithSystemSymbolName: &*ns_string(name),
            accessibilityDescription: None::<&AnyObject>
        ];
        if let Some(img) = &img {
            let _: () = msg_send![&**img, setTemplate: true];
        }
        img
    }
}

/// 메뉴 항목 아이콘 설정/제거.
pub fn set_item_image(item: &AnyObject, image: Option<&AnyObject>) {
    let _: () = unsafe { msg_send![item, setImage: image] };
}

pub fn set_tag(item: &AnyObject, tag: isize) {
    let _: () = unsafe { msg_send![item, setTag: tag] };
}

pub fn item_tag(item: &AnyObject) -> isize {
    unsafe { msg_send![item, tag] }
}

pub fn set_submenu(item: &AnyObject, submenu: &AnyObject) {
    let _: () = unsafe { msg_send![item, setSubmenu: submenu] };
}

pub fn remove_status_item(item: &AnyObject) {
    unsafe {
        let bar: Id = msg_send![class!(NSStatusBar), systemStatusBar];
        let _: () = msg_send![&*bar, removeStatusItem: item];
    }
}

/// 상태 항목 버튼에 글자 표시 (메뉴 막대 지표).
pub fn set_button_attributed_title(button: &AnyObject, title: &AnyObject) {
    let _: () = unsafe { msg_send![button, setAttributedTitle: title] };
}

pub fn monospaced_digit_font(size: f64, bold: bool) -> Id {
    let weight = if bold { 0.4f64 } else { 0.0f64 };
    unsafe { msg_send![class!(NSFont), monospacedDigitSystemFontOfSize: size, weight: weight] }
}

/// NSNotificationCenter.defaultCenter 구독.
pub fn observe_default_center(target: &AnyObject, selector: Sel, name: &str) {
    unsafe {
        let nc: Id = msg_send![class!(NSNotificationCenter), defaultCenter];
        let _: () = msg_send![
            &*nc,
            addObserver: target,
            selector: selector,
            name: &*ns_string(name),
            object: None::<&AnyObject>
        ];
    }
}

// ── NSUserDefaults (설정 저장) ─────────────────────────────────────────

fn user_defaults() -> Id {
    unsafe { msg_send![class!(NSUserDefaults), standardUserDefaults] }
}

pub fn defaults_bool(key: &str, default: bool) -> bool {
    unsafe {
        let d = user_defaults();
        let k = ns_string(key);
        let obj: Option<Id> = msg_send![&*d, objectForKey: &*k];
        if obj.is_none() {
            return default;
        }
        msg_send![&*d, boolForKey: &*k]
    }
}

pub fn defaults_set_bool(key: &str, value: bool) {
    unsafe {
        let d = user_defaults();
        let _: () = msg_send![&*d, setBool: value, forKey: &*ns_string(key)];
    }
}

// ── URL / 파일 열기, 상태 항목 위치 기억 ──────────────────────────────

/// 기본 브라우저로 주소 열기 (어느 스레드에서나 호출 가능).
pub fn open_url(url: &str) {
    unsafe {
        let nsurl: Option<Id> = msg_send![class!(NSURL), URLWithString: &*ns_string(url)];
        let Some(nsurl) = nsurl else { return };
        let ws: Id = msg_send![class!(NSWorkspace), sharedWorkspace];
        let _: bool = msg_send![&*ws, openURL: &*nsurl];
    }
}

/// Finder 로 폴더/파일 열기.
pub fn open_path(path: &std::path::Path) {
    unsafe {
        let nsurl: Option<Id> =
            msg_send![class!(NSURL), fileURLWithPath: &*ns_string(&path.to_string_lossy())];
        let Some(nsurl) = nsurl else { return };
        let ws: Id = msg_send![class!(NSWorkspace), sharedWorkspace];
        let _: bool = msg_send![&*ws, openURL: &*nsurl];
    }
}

/// ⌘ 드래그로 옮긴 상태 항목 위치를 macOS 가 이 이름으로 기억하게 한다.
pub fn status_item_set_autosave_name(item: &AnyObject, name: &str) {
    let _: () = unsafe { msg_send![item, setAutosaveName: &*ns_string(name)] };
}

pub fn defaults_int(key: &str) -> isize {
    unsafe {
        let d = user_defaults();
        msg_send![&*d, integerForKey: &*ns_string(key)]
    }
}

pub fn defaults_set_int(key: &str, value: isize) {
    unsafe {
        let d = user_defaults();
        let _: () = msg_send![&*d, setInteger: value, forKey: &*ns_string(key)];
    }
}

/// 메뉴 항목에 마우스를 올리면 보이는 설명.
pub fn set_tooltip(item: &AnyObject, text: &str) {
    let _: () = unsafe { msg_send![item, setToolTip: &*ns_string(text)] };
}

pub fn defaults_has(key: &str) -> bool {
    unsafe {
        let d = user_defaults();
        let obj: Option<Id> = msg_send![&*d, objectForKey: &*ns_string(key)];
        obj.is_some()
    }
}

/// 버튼의 템플릿 이미지 색 (None = 시스템 기본).
pub fn set_content_tint(button: &AnyObject, color: Option<&AnyObject>) {
    let _: () = unsafe { msg_send![button, setContentTintColor: color] };
}

/// 클립보드에 텍스트 복사.
pub fn copy_to_clipboard(text: &str) {
    unsafe {
        let pb: Id = msg_send![class!(NSPasteboard), generalPasteboard];
        let _: isize = msg_send![&*pb, clearContents];
        let _: bool = msg_send![&*pb, setString: &*ns_string(text), forType: &*ns_string("public.utf8-plain-text")];
    }
}

/// 확인 대화상자. 첫 번째 버튼(ok)을 누르면 true.
pub fn confirm(app: &AnyObject, message: &str, info: &str, ok: &str, cancel: &str) -> bool {
    unsafe {
        let _: () = msg_send![app, activateIgnoringOtherApps: true];
        let alloc: Allocated<AnyObject> = msg_send![class!(NSAlert), alloc];
        let alert: Id = msg_send![alloc, init];
        let _: () = msg_send![&*alert, setMessageText: &*ns_string(message)];
        let _: () = msg_send![&*alert, setInformativeText: &*ns_string(info)];
        let _: Id = msg_send![&*alert, addButtonWithTitle: &*ns_string(ok)];
        let _: Id = msg_send![&*alert, addButtonWithTitle: &*ns_string(cancel)];
        let resp: isize = msg_send![&*alert, runModal];
        resp == 1000 // NSAlertFirstButtonReturn
    }
}

// ── NSView 구성 (대시보드 · 설정 창) ────────────────────────────────────
// 좌표는 AppKit 기본(왼쪽 아래 원점). 위에서부터 배치할 때는 `top_rect` 로 바꾼다.

/// 높이 `parent_h` 인 부모 안에서, 위에서 `top` 만큼 떨어진 사각형.
pub fn top_rect(parent_h: f64, x: f64, top: f64, w: f64, h: f64) -> Rect {
    Rect { origin: Point { x, y: parent_h - top - h }, size: Size { width: w, height: h } }
}

pub fn new_view(frame: Rect) -> Id {
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class!(NSView), alloc];
        msg_send![alloc, initWithFrame: frame]
    }
}

pub fn add_subview(parent: &AnyObject, child: &AnyObject) {
    let _: () = unsafe { msg_send![parent, addSubview: child] };
}

pub fn set_view_frame(view: &AnyObject, frame: Rect) {
    let _: () = unsafe { msg_send![view, setFrame: frame] };
}

/// NSAutoresizingMaskOptions: 부모 크기가 바뀔 때 어떻게 따라갈지
pub const RESIZE_MIN_X: usize = 1; // 오른쪽에 붙어 있기 (왼쪽 여백이 늘어남)
pub const RESIZE_WIDTH: usize = 2; // 폭이 같이 늘어남

pub fn set_autoresizing(view: &AnyObject, mask: usize) {
    let _: () = unsafe { msg_send![view, setAutoresizingMask: mask] };
}

/// 둥근 모서리 배경 (레이어). 색은 sRGB + 투명도.
pub fn set_view_background(view: &AnyObject, color: &OwnedCGColor, radius: f64) {
    if let Some(layer) = view_layer(view) {
        let _: () = unsafe { msg_send![&*layer, setCornerRadius: radius] };
        layer_set_background(&layer, color);
    }
}

/// NSTextAlignment (macOS): 왼쪽 0, 오른쪽 1, 가운데 2
pub const ALIGN_LEFT: isize = 0;
pub const ALIGN_RIGHT: isize = 1;

/// 편집할 수 없는 한 줄 글자 (NSTextField labelWithString:)
pub fn new_label(text: &str, font: &AnyObject, color: &AnyObject, align: isize, frame: Rect) -> Id {
    unsafe {
        let label: Id = msg_send![class!(NSTextField), labelWithString: &*ns_string(text)];
        let _: () = msg_send![&*label, setFont: font];
        let _: () = msg_send![&*label, setTextColor: color];
        let _: () = msg_send![&*label, setAlignment: align];
        let _: () = msg_send![&*label, setLineBreakMode: 4isize]; // 넘치면 끝을 … 로
        let _: () = msg_send![&*label, setFrame: frame];
        label
    }
}

pub fn set_label_text(label: &AnyObject, text: &str) {
    let _: () = unsafe { msg_send![label, setStringValue: &*ns_string(text)] };
}

pub fn set_label_color(label: &AnyObject, color: &AnyObject) {
    let _: () = unsafe { msg_send![label, setTextColor: color] };
}

pub fn new_image_view(frame: Rect) -> Id {
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class!(NSImageView), alloc];
        let v: Id = msg_send![alloc, initWithFrame: frame];
        let _: () = msg_send![&*v, setImageScaling: 0isize]; // 비율 유지하며 줄이기만
        v
    }
}

pub fn set_image_view_image(view: &AnyObject, image: Option<&AnyObject>) {
    let _: () = unsafe { msg_send![view, setImage: image] };
}

/// 메뉴 항목 자리에 직접 만든 뷰를 넣는다.
pub fn set_item_view(item: &AnyObject, view: &AnyObject) {
    let _: () = unsafe { msg_send![item, setView: view] };
}

pub fn system_red() -> Id {
    unsafe { msg_send![class!(NSColor), systemRedColor] }
}

pub fn system_orange() -> Id {
    unsafe { msg_send![class!(NSColor), systemOrangeColor] }
}

pub fn system_green() -> Id {
    unsafe { msg_send![class!(NSColor), systemGreenColor] }
}

// ── 설정 창 컨트롤 ─────────────────────────────────────────────────────

pub fn new_checkbox(title: &str, target: &AnyObject, action: Sel, tag: isize, frame: Rect) -> Id {
    unsafe {
        let b: Id = msg_send![class!(NSButton), checkboxWithTitle: &*ns_string(title), target: target, action: action];
        let _: () = msg_send![&*b, setTag: tag];
        let _: () = msg_send![&*b, setFrame: frame];
        b
    }
}

pub fn set_control_on(control: &AnyObject, on: bool) {
    let _: () = unsafe { msg_send![control, setState: if on { 1isize } else { 0isize }] };
}

pub fn set_control_enabled(control: &AnyObject, enabled: bool) {
    let _: () = unsafe { msg_send![control, setEnabled: enabled] };
}

pub fn new_popup(titles: &[&str], target: &AnyObject, action: Sel, frame: Rect) -> Id {
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class!(NSPopUpButton), alloc];
        let p: Id = msg_send![alloc, initWithFrame: frame, pullsDown: false];
        for t in titles {
            let _: () = msg_send![&*p, addItemWithTitle: &*ns_string(t)];
        }
        let _: () = msg_send![&*p, setTarget: target];
        let _: () = msg_send![&*p, setAction: action];
        p
    }
}

pub fn popup_select(popup: &AnyObject, index: isize) {
    let _: () = unsafe { msg_send![popup, selectItemAtIndex: index] };
}

pub fn popup_selected(popup: &AnyObject) -> isize {
    unsafe { msg_send![popup, indexOfSelectedItem] }
}

/// 닫아도 해제되지 않는 일반 창 (제목 · 닫기 버튼).
pub fn new_window(title: &str, width: f64, height: f64) -> Id {
    unsafe {
        let alloc: Allocated<AnyObject> = msg_send![class!(NSWindow), alloc];
        let rect = Rect { origin: Point::default(), size: Size { width, height } };
        // NSWindowStyleMaskTitled | Closable, NSBackingStoreBuffered
        let w: Id = msg_send![alloc, initWithContentRect: rect, styleMask: 3usize, backing: 2usize, defer: false];
        let _: () = msg_send![&*w, setReleasedWhenClosed: false];
        let _: () = msg_send![&*w, setTitle: &*ns_string(title)];
        w
    }
}

pub fn window_content_view(window: &AnyObject) -> Id {
    unsafe { msg_send![window, contentView] }
}

/// 창을 앞으로 (메뉴 막대 전용 앱이라 앱도 활성화).
pub fn show_window(app: &AnyObject, window: &AnyObject) {
    unsafe {
        let _: () = msg_send![app, activateIgnoringOtherApps: true];
        let _: () = msg_send![window, center];
        let _: () = msg_send![window, makeKeyAndOrderFront: None::<&AnyObject>];
    }
}

pub fn window_visible(window: &AnyObject) -> bool {
    unsafe { msg_send![window, isVisible] }
}

/// 일반 누름 버튼
pub fn new_button(title: &str, target: &AnyObject, action: Sel, frame: Rect) -> Id {
    unsafe {
        let b: Id = msg_send![class!(NSButton), buttonWithTitle: &*ns_string(title), target: target, action: action];
        let _: () = msg_send![&*b, setFrame: frame];
        b
    }
}

pub fn defaults_string(key: &str) -> Option<String> {
    unsafe {
        let d = user_defaults();
        let s: Option<Retained<NSString>> = msg_send![&*d, stringForKey: &*ns_string(key)];
        s.map(|s| s.to_string())
    }
}

pub fn defaults_set_string(key: &str, value: Option<&str>) {
    unsafe {
        let d = user_defaults();
        match value {
            Some(v) => {
                let _: () = msg_send![&*d, setObject: &*ns_string(v), forKey: &*ns_string(key)];
            }
            None => {
                let _: () = msg_send![&*d, removeObjectForKey: &*ns_string(key)];
            }
        }
    }
}

/// 다른 앱(예전 이름의 이 앱)의 저장된 설정을 한 번만 가져온다. `marker` 는 가져왔다는 표시.
/// `rename`: 키 이름 안에서 바꿀 말 (상태 항목 위치는 항목 이름이 키에 들어 있다).
pub fn defaults_import(domain: &str, marker: &str, rename: &[(&str, &str)]) {
    if defaults_has(marker) {
        return;
    }
    unsafe {
        let d = user_defaults();
        let old: Option<Id> = msg_send![&*d, persistentDomainForName: &*ns_string(domain)];
        if let Some(old) = old {
            let keys: Id = msg_send![&*old, allKeys];
            let n: usize = msg_send![&*keys, count];
            for i in 0..n {
                let key: Retained<NSString> = msg_send![&*keys, objectAtIndex: i];
                let value: Option<Id> = msg_send![&*old, objectForKey: &*key];
                let Some(value) = value else { continue };
                let name = rename.iter().fold(key.to_string(), |k, (from, to)| k.replace(from, to));
                let _: () = msg_send![&*d, setObject: &*value, forKey: &*ns_string(&name)];
            }
        }
    }
    defaults_set_bool(marker, true);
}

/// 1초 뒤 다시 실행하도록 예약하고 지금 앱을 끝낸다 (중복 실행 잠금이 풀린 다음에 뜨도록).
pub fn relaunch_app() {
    let target = unsafe {
        let bundle: Option<Id> = msg_send![class!(NSBundle), mainBundle];
        let path: Option<Retained<NSString>> = bundle.and_then(|b| msg_send![&*b, bundlePath]);
        path.map(|p| p.to_string())
    };
    let spawned = match target {
        Some(app) if app.ends_with(".app") => std::process::Command::new("/bin/sh")
            .args(["-c", "sleep 1; /usr/bin/open -n \"$0\"", app.as_str()])
            .spawn(),
        _ => match std::env::current_exe() {
            Ok(exe) => std::process::Command::new("/bin/sh")
                .args(["-c", "sleep 1; exec \"$0\""])
                .arg(exe)
                .spawn(),
            Err(e) => Err(e),
        },
    };
    if spawned.is_ok() {
        terminate(&shared_app());
    }
}
