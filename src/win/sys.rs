//! Win32 도우미: 중복 실행 방지, 메시지 상자, 레지스트리, 잠자기 방지, 열기, 클립보드.

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalFree, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, GetSystemMetricsForDpi, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_SETFOREGROUND, MB_YESNO, SM_CXSMICON,
    SW_SHOWNORMAL,
};

/// 널 문자로 끝나는 UTF-16 문자열
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 고해상도 화면에서 흐리지 않게 (트레이 아이콘을 실제 픽셀 크기로 만든다).
pub fn enable_dpi_awareness() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// 트레이 아이콘 크기 (px). 100% 배율에서 16, 150% 에서 24 …
pub fn tray_icon_px() -> u32 {
    let px = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };
    (px as u32).clamp(16, 64)
}

/// 이름 있는 뮤텍스로 중복 실행을 막는다. 프로세스가 끝나면 OS 가 자동으로 닫는다.
pub struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// 이미 실행 중이면 None.
pub fn single_instance() -> Option<InstanceGuard> {
    let name = wide("Local\\RunCat-Rust");
    unsafe {
        let h = CreateMutexW(null(), 0, name.as_ptr());
        if h.is_null() {
            // 뮤텍스를 만들 수 없으면 막지 않고 실행
            return Some(InstanceGuard(h));
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(h);
            return None;
        }
        Some(InstanceGuard(h))
    }
}

pub fn message_box(text: &str, caption: &str) {
    let (t, c) = (wide(text), wide(caption));
    unsafe {
        MessageBoxW(null_mut(), t.as_ptr(), c.as_ptr(), MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND);
    }
}

/// 예 / 아니요 확인
pub fn confirm(text: &str, caption: &str) -> bool {
    let (t, c) = (wide(text), wide(caption));
    unsafe { MessageBoxW(null_mut(), t.as_ptr(), c.as_ptr(), MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND) == IDYES }
}

/// 주소 · 프로그램 · 폴더 열기
pub fn open(target: &str) {
    let (verb, t) = (wide("open"), wide(target));
    unsafe {
        ShellExecuteW(null_mut(), verb.as_ptr(), t.as_ptr(), null(), null(), SW_SHOWNORMAL);
    }
}

// ── 레지스트리 (HKCU) ──────────────────────────────────────────────────

fn reg_get_dword(subkey: &str, name: &str) -> Option<u32> {
    let (k, n) = (wide(subkey), wide(name));
    let mut data: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            k.as_ptr(),
            n.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut data as *mut u32).cast::<c_void>(),
            &mut size,
        )
    };
    (rc == ERROR_SUCCESS).then_some(data)
}

fn reg_has_string(subkey: &str, name: &str) -> bool {
    let (k, n) = (wide(subkey), wide(name));
    let mut size: u32 = 0;
    let rc = unsafe { RegGetValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr(), RRF_RT_REG_SZ, null_mut(), null_mut(), &mut size) };
    rc == ERROR_SUCCESS
}

pub fn reg_set_string(subkey: &str, name: &str, value: &str) -> bool {
    let (k, n, v) = (wide(subkey), wide(name), wide(value));
    let rc = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            k.as_ptr(),
            n.as_ptr(),
            REG_SZ,
            v.as_ptr().cast::<c_void>(),
            (v.len() * 2) as u32,
        )
    };
    rc == ERROR_SUCCESS
}

fn reg_delete(subkey: &str, name: &str) -> bool {
    let (k, n) = (wide(subkey), wide(name));
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr()) == ERROR_SUCCESS }
}

/// 작업 표시줄이 밝은 테마인지 (아이콘을 검정으로 그릴지)
pub fn taskbar_is_light() -> bool {
    reg_get_dword("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", "SystemUsesLightTheme") == Some(1)
}

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_NAME: &str = "RunCat-Rust";

/// Windows 시작 시 자동 실행 여부
pub fn autostart_enabled() -> bool {
    reg_has_string(RUN_KEY, RUN_NAME)
}

pub fn set_autostart(on: bool) -> bool {
    if on {
        let Ok(exe) = std::env::current_exe() else { return false };
        reg_set_string(RUN_KEY, RUN_NAME, &format!("\"{}\"", exe.display()))
    } else {
        reg_delete(RUN_KEY, RUN_NAME) || !autostart_enabled()
    }
}

// ── 잠자기 방지 ────────────────────────────────────────────────────────

/// 켜면 자리를 비워도 시스템이 잠들지 않는다 (화면은 평소대로 꺼짐).
/// 이 설정은 호출한 스레드에 묶이므로 메인 스레드에서 부른다.
pub fn prevent_sleep(on: bool) {
    let flags = if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
    unsafe {
        SetThreadExecutionState(flags);
    }
}

// ── 클립보드 ──────────────────────────────────────────────────────────

pub fn copy_to_clipboard(text: &str) -> bool {
    let w = wide(text);
    let bytes = w.len() * 2;
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return false;
        }
        EmptyClipboard();
        let mem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        let mut ok = false;
        if !mem.is_null() {
            let p = GlobalLock(mem).cast::<u16>();
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                GlobalUnlock(mem);
                // 성공하면 메모리는 클립보드가 가진다.
                ok = !SetClipboardData(CF_UNICODETEXT as u32, mem).is_null();
            }
            if !ok {
                GlobalFree(mem);
            }
        }
        CloseClipboard();
        ok
    }
}
