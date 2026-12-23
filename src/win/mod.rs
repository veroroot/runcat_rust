//! Windows 앱: 작업 표시줄 트레이 아이콘 + 메뉴.
//!
//! macOS 와 같은 공용 모듈(AI 사용량, 알림 기준, 문구)을 쓰고, 화면 · 지표 수집 · 설정 저장만 Windows 용이다.

mod app;
mod collector;
mod gpu;
mod icons;
mod ui;
pub mod dpapi;
pub mod prefs;
pub mod sys;

use std::sync::Arc;
use std::thread;

use crate::i18n::t;
use crate::state::Shared;

pub fn run() {
    sys::enable_dpi_awareness();
    let instance = sys::single_instance();
    if instance.is_ok() {
        crate::migrate::run();
    }
    crate::i18n::init();

    let guard = match instance {
        Ok(guard) => guard,
        Err(sys::Running::ThisApp) => {
            sys::message_box(
                t(
                    "TrayPaws 가 이미 실행 중입니다.\n작업 표시줄 오른쪽 알림 영역(^)을 확인하세요.",
                    "TrayPaws is already running.\nLook in the notification area (^) on the taskbar.",
                ),
                "TrayPaws",
            );
            return;
        }
        Err(sys::Running::OldApp) => {
            sys::message_box(
                t(
                    "예전 이름의 앱(RunCat)이 실행 중입니다.\nRunCat 이 TrayPaws 로 이름을 바꿨습니다. RunCat 을 종료한 뒤 TrayPaws 를 다시 실행하세요. 설정은 그대로 옮겨집니다.",
                    "The app under its old name (RunCat) is running.\nRunCat is now called TrayPaws. Quit RunCat, then start TrayPaws again. Your settings will be carried over.",
                ),
                "TrayPaws",
            );
            return;
        }
    };

    let shared = Arc::new(Shared::default());
    // AI 스레드가 첫 조회 결과를 내기 전에 경고 알림 설정을 반영해 둔다.
    app::load_alert_settings(&shared);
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
            .spawn(move || crate::ai::run(shared))
            .expect("failed to spawn ai usage thread");
    }

    let exit = match app::App::new(shared) {
        Ok(app) => app.run(),
        Err(e) => {
            sys::message_box(&format!("TrayPaws: {e}"), "TrayPaws");
            return;
        }
    };
    // 트레이 아이콘은 App 이 사라질 때 지워진다 (run 이 self 를 소비).
    if let app::Exit::Relaunch = exit {
        // 중복 실행 잠금을 먼저 풀어야 새 프로세스가 뜬다.
        drop(guard);
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).spawn();
        }
    }
}
