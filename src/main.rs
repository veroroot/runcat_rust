//! RunCat (Rust) — 메뉴 막대(macOS) · 작업 표시줄 트레이(Windows) 리소스 모니터.
//!
//! 구조
//! - 공용: `state` · `ai/*` (AI 사용량) · `notify` (경고 판단) · `graph` · `logos` · `format` · `i18n` · `common`
//! - macOS: `collector` · `controller` · `appkit` · `runner` · `dashboard` · `settings` · `metrics/*` (IOKit, SMC …)
//! - Windows: `win/*` (트레이 아이콘 · 메뉴 · 수집 · 설정 파일 · 토스트)

// Windows 에서 실행할 때 콘솔 창을 띄우지 않는다.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(any(target_os = "macos", windows)))]
compile_error!("runcat supports macOS and Windows only / runcat 은 macOS · Windows 전용입니다.");

// 공용 (Windows 는 아직 대시보드 · 그래프 등을 쓰지 않아 일부 항목이 쓰이지 않는다)
#[cfg_attr(windows, allow(dead_code))]
mod ai;
mod common;
#[cfg_attr(windows, allow(dead_code))]
mod format;
#[cfg_attr(windows, allow(dead_code))]
mod graph;
mod i18n;
#[cfg_attr(windows, allow(dead_code))]
mod logos;
#[cfg_attr(windows, allow(dead_code))]
mod metrics;
#[cfg_attr(windows, allow(dead_code))]
mod notify;
#[cfg_attr(windows, allow(dead_code))]
mod state;

// macOS
#[cfg(target_os = "macos")]
mod appkit;
#[cfg(target_os = "macos")]
mod collector;
#[cfg(target_os = "macos")]
mod controller;
#[cfg(target_os = "macos")]
mod dashboard;
#[cfg(target_os = "macos")]
mod ffi;
#[cfg(target_os = "macos")]
mod hotkey;
#[cfg(target_os = "macos")]
mod power;
#[cfg(target_os = "macos")]
mod runner;
#[cfg(target_os = "macos")]
mod safe_storage;
#[cfg(target_os = "macos")]
mod settings;

// Windows
#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() {
    win::run();
}

#[cfg(target_os = "macos")]
use std::fs::{File, OpenOptions};
#[cfg(target_os = "macos")]
use std::os::fd::AsRawFd;
#[cfg(target_os = "macos")]
use std::sync::Arc;
#[cfg(target_os = "macos")]
use std::thread;

#[cfg(target_os = "macos")]
use objc2::MainThreadMarker;

#[cfg(target_os = "macos")]
enum InstanceLock {
    /// 이 프로세스가 유일한 인스턴스. 파일을 닫으면 잠금이 풀리므로 종료 시까지 보관한다.
    Acquired(#[allow(dead_code)] File),
    AlreadyRunning,
    /// 잠금 파일을 만들 수 없음 → 막지 않고 그냥 실행
    Unavailable,
}

#[cfg(target_os = "macos")]
/// 사용자별 임시 폴더($TMPDIR)의 잠금 파일로 중복 실행을 막는다.
/// flock 은 프로세스가 종료(비정상 종료 포함)되면 OS 가 자동으로 해제한다.
fn acquire_instance_lock() -> InstanceLock {
    let path = std::env::temp_dir().join("runcat-rust.lock");
    let Ok(file) = OpenOptions::new().create(true).truncate(false).write(true).open(&path) else {
        return InstanceLock::Unavailable;
    };
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        InstanceLock::Acquired(file)
    } else if std::io::Error::last_os_error().raw_os_error() == Some(libc::EWOULDBLOCK) {
        InstanceLock::AlreadyRunning
    } else {
        InstanceLock::Unavailable
    }
}

#[cfg(target_os = "macos")]
fn main() {
    let mtm = MainThreadMarker::new().expect("must run on the main thread");
    i18n::init();

    let _instance_lock = match acquire_instance_lock() {
        InstanceLock::AlreadyRunning => {
            eprintln!("runcat: already running");
            let app = appkit::shared_app();
            appkit::set_accessory_policy(&app);
            appkit::show_alert(
                &app,
                crate::i18n::t("RunCat 이 이미 실행 중입니다.", "RunCat is already running."),
                crate::i18n::t("메뉴 막대의 강아지 아이콘을 확인하세요.", "Look for the running dog icon in the menu bar."),
            );
            return;
        }
        lock => lock,
    };
    let shared = Arc::new(state::Shared::default());
    // AI 스레드가 첫 조회 결과를 내기 전에 경고 알림 설정을 반영해 둔다.
    controller::load_alert_settings(&shared);

    {
        let shared = shared.clone();
        thread::Builder::new()
            .name("runcat-collector".into())
            .spawn(move || collector::run(shared))
            .expect("failed to spawn collector thread");
    }

    {
        let shared = shared.clone();
        thread::Builder::new()
            .name("runcat-ai-usage".into())
            .spawn(move || ai::run(shared))
            .expect("failed to spawn ai usage thread");
    }

    let app = appkit::shared_app();
    appkit::set_accessory_policy(&app);
    let _controller = controller::Controller::new(mtm, shared);
    appkit::run(&app);
}
