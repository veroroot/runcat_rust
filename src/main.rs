//! TrayPaws — 메뉴 막대(macOS) · 작업 표시줄 트레이(Windows) 리소스 모니터.
//!
//! 구조
//! - 공용: `state` · `ai/*` (AI 사용량) · `notify` (경고 판단) · `graph` · `logos` · `format` · `i18n` · `common`
//! - macOS: `collector` · `controller` · `appkit` · `runner` · `dashboard` · `settings` · `metrics/*` (IOKit, SMC …)
//! - Windows: `win/*` (트레이 아이콘 · 메뉴 · 수집 · 설정 파일 · 토스트)

// Windows 에서 실행할 때 콘솔 창을 띄우지 않는다.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(any(target_os = "macos", windows)))]
compile_error!("traypaws supports macOS and Windows only / traypaws 는 macOS · Windows 전용입니다.");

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
mod migrate;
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
fn acquire_instance_lock(name: &str) -> InstanceLock {
    let path = std::env::temp_dir().join(name);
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
    // 예전 이름(RunCat 0.3.x)의 잠금도 함께 잡아 두 앱이 동시에 뜨지 않게 한다.
    let _instance_lock = acquire_instance_lock("traypaws.lock");
    let _old_app_lock = acquire_instance_lock("runcat-rust.lock");
    let running = matches!(_instance_lock, InstanceLock::AlreadyRunning);
    let old_running = matches!(_old_app_lock, InstanceLock::AlreadyRunning);
    if !running && !old_running {
        migrate::run();
    }
    i18n::init();

    if running || old_running {
        eprintln!("traypaws: already running");
        let app = appkit::shared_app();
        appkit::set_accessory_policy(&app);
        let (title, text) = if running {
            (
                i18n::t("TrayPaws 가 이미 실행 중입니다.", "TrayPaws is already running."),
                i18n::t("메뉴 막대의 러너 아이콘을 확인하세요.", "Look for the runner icon in the menu bar."),
            )
        } else {
            (
                i18n::t("예전 이름의 앱(RunCat)이 실행 중입니다.", "The app under its old name (RunCat) is running."),
                i18n::t(
                    "RunCat 이 TrayPaws 로 이름을 바꿨습니다. RunCat 을 종료하고 응용 프로그램 폴더에서 RunCat.app 을 지운 뒤 TrayPaws 를 다시 여세요. 설정은 그대로 옮겨집니다.",
                    "RunCat is now called TrayPaws. Quit RunCat, delete RunCat.app from Applications, then open TrayPaws again. Your settings will be carried over.",
                ),
            )
        };
        appkit::show_alert(&app, title, text);
        return;
    }
    let shared = Arc::new(state::Shared::default());
    // AI 스레드가 첫 조회 결과를 내기 전에 경고 알림 설정을 반영해 둔다.
    controller::load_alert_settings(&shared);

    {
        let shared = shared.clone();
        thread::Builder::new()
            .name("traypaws-collector".into())
            .spawn(move || collector::run(shared))
            .expect("failed to spawn collector thread");
    }

    {
        let shared = shared.clone();
        thread::Builder::new()
            .name("traypaws-ai-usage".into())
            .spawn(move || ai::run(shared))
            .expect("failed to spawn ai usage thread");
    }

    let app = appkit::shared_app();
    appkit::set_accessory_policy(&app);
    let _controller = controller::Controller::new(mtm, shared);
    appkit::run(&app);
}
