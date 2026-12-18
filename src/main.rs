//! RunCat (Rust) — Apple Silicon / Ollama 친화적인 macOS 메뉴바 리소스 모니터.
//!
//! 구조
//! - `collector` : 백그라운드 스레드에서 지표 수집 → `state::Shared` 에 기록
//! - `controller`: 메인 스레드에서 아이콘 애니메이션 · 메뉴 렌더링
//! - `metrics/*` : 지표별 수집기 (IOKit, SMC, IOHID, IOPS, sysinfo, Ollama API)
//! - `ai/*`      : Claude / Codex / Cursor 사용량 조회 스레드

#[cfg(not(target_os = "macos"))]
compile_error!("runcat is macOS only / runcat 은 macOS 전용입니다.");

mod ai;
mod appkit;
mod collector;
mod controller;
mod dashboard;
mod ffi;
mod format;
mod graph;
mod hotkey;
mod i18n;
mod logos;
mod metrics;
mod notify;
mod power;
mod runner;
mod settings;
mod state;

use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::sync::Arc;
use std::thread;

use objc2::MainThreadMarker;

enum InstanceLock {
    /// 이 프로세스가 유일한 인스턴스. 파일을 닫으면 잠금이 풀리므로 종료 시까지 보관한다.
    Acquired(#[allow(dead_code)] File),
    AlreadyRunning,
    /// 잠금 파일을 만들 수 없음 → 막지 않고 그냥 실행
    Unavailable,
}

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
                crate::i18n::t("메뉴 막대의 고양이 아이콘을 확인하세요.", "Look for the cat icon in the menu bar."),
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
