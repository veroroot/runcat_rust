//! RunCat (Rust) — Apple Silicon / Ollama 친화적인 macOS 메뉴바 리소스 모니터.
//!
//! 구조
//! - `collector` : 백그라운드 스레드에서 지표 수집 → `state::Shared` 에 기록
//! - `controller`: 메인 스레드에서 아이콘 애니메이션 · 메뉴 렌더링
//! - `metrics/*` : 지표별 수집기 (IOKit, SMC, IOHID, IOPS, sysinfo, Ollama API)
//! - `ai/*`      : Claude / Codex / Cursor 사용량 조회 스레드

#[cfg(not(target_os = "macos"))]
compile_error!("runcat 은 macOS 전용입니다.");

mod ai;
mod appkit;
mod collector;
mod controller;
mod ffi;
mod format;
mod graph;
mod metrics;
mod state;

use std::sync::Arc;
use std::thread;

use objc2::MainThreadMarker;

fn main() {
    let mtm = MainThreadMarker::new().expect("must run on the main thread");
    let shared = Arc::new(state::Shared::default());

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
