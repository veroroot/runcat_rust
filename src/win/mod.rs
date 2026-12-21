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
    crate::i18n::init();

    let Some(guard) = sys::single_instance() else {
        sys::message_box(
            t(
                "RunCat 이 이미 실행 중입니다.\n작업 표시줄 오른쪽 알림 영역(^)을 확인하세요.",
                "RunCat is already running.\nLook in the notification area (^) on the taskbar.",
            ),
            "RunCat",
        );
        return;
    };

    let shared = Arc::new(Shared::default());
    // AI 스레드가 첫 조회 결과를 내기 전에 경고 알림 설정을 반영해 둔다.
    app::load_alert_settings(&shared);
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
            .spawn(move || crate::ai::run(shared))
            .expect("failed to spawn ai usage thread");
    }

    let exit = match app::App::new(shared) {
        Ok(app) => app.run(),
        Err(e) => {
            sys::message_box(&format!("RunCat: {e}"), "RunCat");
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
