//! Win32 도우미: 중복 실행 방지, 메시지 상자, 레지스트리, 잠자기 방지, 열기, 클립보드.

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, GlobalFree, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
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

/// 이미 실행 중인 앱
pub enum Running {
    ThisApp,
    /// 예전 이름(RunCat 0.3.x)의 앱
    OldApp,
}

/// 예전 이름의 뮤텍스도 함께 잡아 두 앱이 동시에 뜨지 않게 한다.
pub fn single_instance() -> Result<[InstanceGuard; 2], Running> {
    let this = named_mutex("Local\\TrayPaws").ok_or(Running::ThisApp)?;
    let old = named_mutex("Local\\RunCat-Rust").ok_or(Running::OldApp)?;
    Ok([this, old])
}

/// 다른 프로세스가 이미 만든 뮤텍스면 None.
fn named_mutex(name: &str) -> Option<InstanceGuard> {
    let name = wide(name);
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
const RUN_NAME: &str = "TrayPaws";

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

/// 0.3.x(RunCat)가 남긴 등록을 정리한다: 자동 실행은 새 이름으로 옮기고, 알림용 앱 ID 는 지운다.
pub fn migrate_registry() {
    const OLD_RUN_NAME: &str = "RunCat-Rust";
    if reg_has_string(RUN_KEY, OLD_RUN_NAME) && set_autostart(true) {
        reg_delete(RUN_KEY, OLD_RUN_NAME);
    }
    let old_app_id = wide("Software\\Classes\\AppUserModelId\\RunCat.Rust");
    unsafe {
        RegDeleteTreeW(HKEY_CURRENT_USER, old_app_id.as_ptr());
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

// ── 프로세스 종료 ─────────────────────────────────────────────────────

/// 프로세스를 끝낸다. 그 사이 PID 가 다른 프로그램으로 바뀌었으면 끝내지 않는다.
pub fn terminate_process(pid: u32, expected_name: &str) -> Result<(), String> {
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    };
    if pid <= 4 || pid == std::process::id() {
        return Err(crate::i18n::t("이 프로세스는 종료할 수 없습니다.", "This process cannot be terminated.").into());
    }
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return Err(crate::tr!(
                "{expected_name} 을(를) 열 수 없습니다. 이미 끝났거나 관리자 권한이 필요한 프로세스입니다.",
                "Cannot open {expected_name}. It has exited or needs administrator rights."
            ));
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let current = if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) != 0 {
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            path.rsplit(['\\', '/']).next().unwrap_or_default().to_string()
        } else {
            String::new()
        };
        if !current.is_empty() && !current.eq_ignore_ascii_case(expected_name) {
            CloseHandle(h);
            return Err(crate::tr!(
                "PID {pid} 가 이제 다른 프로세스({current})라서 종료하지 않았습니다.",
                "PID {pid} now belongs to another process ({current}); not terminated."
            ));
        }
        let ok = TerminateProcess(h, 1) != 0;
        CloseHandle(h);
        if ok {
            Ok(())
        } else {
            Err(crate::tr!(
                "{expected_name} 을(를) 종료하지 못했습니다 (권한 없음).",
                "Could not terminate {expected_name} (access denied)."
            ))
        }
    }
}

// ── 화면 · 입력 ───────────────────────────────────────────────────────

/// 화면 배율 (100% = 1.0)
pub fn dpi_scale() -> f64 {
    (unsafe { GetDpiForSystem() } as f64 / 96.0).max(1.0)
}

/// 주 모니터에서 작업 표시줄을 뺀 영역 (물리 픽셀): (왼쪽, 위, 오른쪽, 아래)
pub fn work_area() -> Option<(i32, i32, i32, i32)> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWORKAREA};
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut r as *mut RECT).cast::<c_void>(), 0) } != 0;
    (ok && r.right > r.left && r.bottom > r.top).then_some((r.left, r.top, r.right, r.bottom))
}

/// 전역 단축키 Ctrl+Alt+R (이 스레드의 메시지 큐로 WM_HOTKEY 가 온다)
pub const HOTKEY_ID: i32 = 1;
pub const HOTKEY_LABEL: &str = "Ctrl+Alt+R";

pub fn register_hotkey() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT};
    unsafe { RegisterHotKey(null_mut(), HOTKEY_ID, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, u32::from(b'R')) != 0 }
}

pub fn unregister_hotkey() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey;
    unsafe {
        UnregisterHotKey(null_mut(), HOTKEY_ID);
    }
}

pub fn current_thread_id() -> u32 {
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

/// 메시지를 기다리는 스레드를 깨운다 (다른 스레드에서 보낸 요청을 바로 처리하도록).
pub fn wake_thread(thread_id: u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP};
    unsafe {
        PostThreadMessageW(thread_id, WM_APP, 0, 0);
    }
}
