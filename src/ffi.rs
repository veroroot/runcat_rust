//! Raw CoreFoundation / IOKit FFI declarations and small safe helpers.
//!
//! Python 원본의 ctypes 선언부(IOKit, CoreFoundation, IOHIDEventSystem, IOPS)를 그대로 옮긴 것.

#![allow(non_upper_case_globals, non_snake_case, non_camel_case_types, dead_code)]

use std::ffi::{c_char, c_void};
use std::ptr;

// ── CoreFoundation ────────────────────────────────────────────────────
pub type CFTypeRef = *const c_void;
pub type CFIndex = isize;
pub type CFTypeID = usize;
pub type Boolean = u8;

pub const kCFStringEncodingUTF8: u32 = 0x0800_0100;
pub const kCFNumberSInt64Type: CFIndex = 4;
pub const kCFNumberFloat64Type: CFIndex = 6;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    pub fn CFRelease(cf: CFTypeRef);
    pub fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID;
    pub fn CFNumberGetTypeID() -> CFTypeID;
    pub fn CFStringGetTypeID() -> CFTypeID;
    pub fn CFBooleanGetTypeID() -> CFTypeID;
    pub fn CFBooleanGetValue(b: CFTypeRef) -> Boolean;
    pub fn CFNumberGetValue(number: CFTypeRef, the_type: CFIndex, value_ptr: *mut c_void) -> Boolean;
    pub fn CFStringCreateWithBytes(
        alloc: CFTypeRef,
        bytes: *const u8,
        num_bytes: CFIndex,
        encoding: u32,
        is_external: Boolean,
    ) -> CFTypeRef;
    pub fn CFStringGetLength(s: CFTypeRef) -> CFIndex;
    pub fn CFStringGetMaximumSizeForEncoding(length: CFIndex, encoding: u32) -> CFIndex;
    pub fn CFStringGetCString(s: CFTypeRef, buf: *mut c_char, size: CFIndex, encoding: u32) -> Boolean;
    pub fn CFDictionaryGetValue(dict: CFTypeRef, key: *const c_void) -> *const c_void;
    pub fn CFArrayGetCount(arr: CFTypeRef) -> CFIndex;
    pub fn CFArrayGetValueAtIndex(arr: CFTypeRef, idx: CFIndex) -> *const c_void;
}

// ── IOKit ─────────────────────────────────────────────────────────────
pub type mach_port_t = u32;
pub type io_object_t = mach_port_t;
pub type io_iterator_t = io_object_t;
pub type io_service_t = io_object_t;
pub type io_connect_t = io_object_t;
pub type kern_return_t = i32;

/// kIOMainPortDefault / kIOMasterPortDefault
pub const kIOMainPortDefault: mach_port_t = 0;

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    pub fn IOServiceMatching(name: *const c_char) -> CFTypeRef;
    /// `matching` 는 소비(consume)됨.
    pub fn IOServiceGetMatchingServices(
        main_port: mach_port_t,
        matching: CFTypeRef,
        existing: *mut io_iterator_t,
    ) -> kern_return_t;
    /// `matching` 는 소비(consume)됨.
    pub fn IOServiceGetMatchingService(main_port: mach_port_t, matching: CFTypeRef) -> io_service_t;
    pub fn IOIteratorNext(iterator: io_iterator_t) -> io_object_t;
    pub fn IORegistryEntryCreateCFProperty(
        entry: io_object_t,
        key: CFTypeRef,
        allocator: CFTypeRef,
        options: u32,
    ) -> CFTypeRef;
    pub fn IOObjectRelease(object: io_object_t) -> kern_return_t;
    pub fn IOServiceOpen(
        service: io_service_t,
        owning_task: mach_port_t,
        type_: u32,
        connect: *mut io_connect_t,
    ) -> kern_return_t;
    pub fn IOServiceClose(connect: io_connect_t) -> kern_return_t;
    pub fn IOConnectCallStructMethod(
        connection: mach_port_t,
        selector: u32,
        input: *const c_void,
        input_size: usize,
        output: *mut c_void,
        output_size: *mut usize,
    ) -> kern_return_t;

    // IOKit/ps (power sources)
    pub fn IOPSCopyExternalPowerAdapterDetails() -> CFTypeRef;
    pub fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
    pub fn IOPSCopyPowerSourcesList(blob: CFTypeRef) -> CFTypeRef;
    pub fn IOPSGetPowerSourceDescription(blob: CFTypeRef, ps: CFTypeRef) -> CFTypeRef;

    // IOHIDEventSystem (private, Apple Silicon 온도 센서)
    pub fn IOHIDEventSystemClientCreate(allocator: CFTypeRef) -> *mut c_void;
    pub fn IOHIDEventSystemClientCopyServices(client: *mut c_void) -> CFTypeRef;
    pub fn IOHIDServiceClientCopyProperty(service: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    pub fn IOHIDServiceClientCopyEvent(
        service: CFTypeRef,
        type_: i64,
        options: i32,
        timestamp: i64,
    ) -> CFTypeRef;
    pub fn IOHIDEventGetFloatValue(event: CFTypeRef, field: i32) -> f64;
}

extern "C" {
    /// `mach_task_self()` 는 C 에서 이 전역변수를 읽는 매크로다.
    pub static mach_task_self_: mach_port_t;
    fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
}

const QOS_CLASS_UTILITY: u32 = 0x11;

/// 백그라운드 스레드를 utility QoS 로: Apple Silicon 에서 효율(E) 코어 위주로 스케줄되어 전력을 아낀다.
pub fn set_current_thread_utility_qos() {
    unsafe {
        pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0);
    }
}

// ── Helpers ───────────────────────────────────────────────────────────

/// Create/Copy 규칙으로 얻은 CF 객체. Drop 시 CFRelease.
pub struct CfOwned(CFTypeRef);

// CF 객체는 스레드 간 이동이 안전하다 (불변 객체 / 참조 카운트는 원자적).
unsafe impl Send for CfOwned {}

impl CfOwned {
    /// # Safety
    /// `p` 는 +1 retain 된 CF 객체이거나 null 이어야 한다.
    pub unsafe fn new(p: CFTypeRef) -> Option<Self> {
        if p.is_null() {
            None
        } else {
            Some(Self(p))
        }
    }

    pub fn as_ptr(&self) -> CFTypeRef {
        self.0
    }
}

impl Drop for CfOwned {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}

/// Rust 문자열로 CFString 생성.
pub fn cfstr(s: &str) -> CfOwned {
    unsafe {
        let p = CFStringCreateWithBytes(
            ptr::null(),
            s.as_ptr(),
            s.len() as CFIndex,
            kCFStringEncodingUTF8,
            0,
        );
        CfOwned::new(p).expect("CFStringCreateWithBytes failed")
    }
}

/// CFDictionary 에서 값 조회 (get 규칙: 반환값은 소유하지 않음).
///
/// # Safety
/// `dict` 는 유효한 CFDictionaryRef 이거나 null 이어야 한다.
pub unsafe fn dict_get(dict: CFTypeRef, key: &str) -> CFTypeRef {
    if dict.is_null() {
        return ptr::null();
    }
    let k = cfstr(key);
    CFDictionaryGetValue(dict, k.as_ptr())
}

/// # Safety
/// `v` 는 유효한 CF 객체이거나 null 이어야 한다.
pub unsafe fn cf_i64(v: CFTypeRef) -> Option<i64> {
    if v.is_null() || CFGetTypeID(v) != CFNumberGetTypeID() {
        return None;
    }
    let mut out: i64 = 0;
    // 부동소수 → 정수 변환은 false 를 반환하지만 값은 (절삭되어) 기록된다.
    CFNumberGetValue(v, kCFNumberSInt64Type, &mut out as *mut i64 as *mut c_void);
    Some(out)
}

/// # Safety
/// `v` 는 유효한 CF 객체이거나 null 이어야 한다.
pub unsafe fn cf_f64(v: CFTypeRef) -> Option<f64> {
    if v.is_null() || CFGetTypeID(v) != CFNumberGetTypeID() {
        return None;
    }
    let mut out: f64 = 0.0;
    CFNumberGetValue(v, kCFNumberFloat64Type, &mut out as *mut f64 as *mut c_void);
    Some(out)
}

/// # Safety
/// `v` 는 유효한 CF 객체이거나 null 이어야 한다.
pub unsafe fn cf_bool(v: CFTypeRef) -> Option<bool> {
    if v.is_null() || CFGetTypeID(v) != CFBooleanGetTypeID() {
        return None;
    }
    Some(CFBooleanGetValue(v) != 0)
}

/// # Safety
/// `v` 는 유효한 CF 객체이거나 null 이어야 한다.
pub unsafe fn cf_string(v: CFTypeRef) -> Option<String> {
    if v.is_null() || CFGetTypeID(v) != CFStringGetTypeID() {
        return None;
    }
    let len = CFStringGetLength(v);
    let cap = CFStringGetMaximumSizeForEncoding(len, kCFStringEncodingUTF8) + 1;
    let mut buf = vec![0u8; cap.max(1) as usize];
    if CFStringGetCString(v, buf.as_mut_ptr() as *mut c_char, cap, kCFStringEncodingUTF8) == 0 {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    Some(String::from_utf8_lossy(&buf[..end]).into_owned())
}
