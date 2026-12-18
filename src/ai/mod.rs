//! AI 서비스(Claude Code / OpenAI Codex / Cursor) 사용량 조회.
//!
//! 각 앱이 로컬에 저장해 둔 로그인 토큰을 **읽기만** 해서 해당 서비스의 사용량 API 를 호출한다.
//! 토큰 갱신(refresh)은 하지 않는다: 갱신하면 원래 앱이 가진 토큰이 무효화될 수 있기 때문.
//! 토큰이 만료되면 원래 앱(claude / codex / Cursor)을 한 번 실행하면 다시 읽힌다.
//!
//! 주의: 세 API 모두 공개 문서가 없는 내부 엔드포인트라 예고 없이 바뀔 수 있다.

mod claude;
mod codex;
mod cursor;
mod http;
pub mod time;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::state::{AiStatus, ProviderUsage, Shared};

/// 메뉴 표시 순서. `State::ai` 의 인덱스와 같다.
pub const PROVIDERS: [&str; 3] = ["Claude", "Codex", "Cursor"];

/// 조회 실패 종류에 따라 표시와 재시도 간격이 달라진다.
#[derive(Debug)]
pub enum FetchError {
    /// 로그인 정보 없음 (앱 미설치/로그아웃) → 메뉴에서 숨김
    NotConfigured,
    /// 토큰 만료/거부 → 사용자 조치 필요 메시지 표시
    Auth(String),
    /// 네트워크 오류 등 일시적 문제 → 이전 값을 유지
    Transient(String),
    /// 429. 다음 시도까지 기다릴 초
    RateLimited(u64),
}

pub type FetchResult = Result<ProviderUsage, FetchError>;

trait Provider: Send {
    fn fetch(&mut self) -> FetchResult;
}

const OK_INTERVAL: Duration = Duration::from_secs(5 * 60);
const RETRY_INTERVAL: Duration = Duration::from_secs(2 * 60);
const IDLE_INTERVAL: Duration = Duration::from_secs(10 * 60);
/// 메뉴를 열었을 때, 마지막 시도가 이보다 오래됐으면 즉시 다시 조회
const MENU_OPEN_REFRESH: Duration = Duration::from_secs(60);

struct Slot {
    provider: Box<dyn Provider>,
    next_at: Instant,
    last_attempt: Option<Instant>,
    /// 429 를 받으면 이 시각 전에는 메뉴를 열어도 조회하지 않는다
    blocked_until: Option<Instant>,
}

impl Slot {
    fn due(&self, now: Instant, menu_open: bool) -> bool {
        if self.blocked_until.is_some_and(|b| now < b) {
            return false;
        }
        now >= self.next_at || (menu_open && self.last_attempt.map_or(true, |t| now - t >= MENU_OPEN_REFRESH))
    }
}

/// 조회 결과를 기존 상태와 합쳐 새 상태와 다음 조회 간격을 정한다.
fn merge(prev: &AiStatus, result: FetchResult) -> (AiStatus, Duration, Option<Duration>) {
    match result {
        Ok(u) => (AiStatus::Ok(u), OK_INTERVAL, None),
        Err(FetchError::NotConfigured) => (AiStatus::NotConfigured, IDLE_INTERVAL, None),
        Err(FetchError::Auth(msg)) => (AiStatus::Error(msg), IDLE_INTERVAL, None),
        Err(FetchError::Transient(msg)) => (keep_stale(prev, msg), RETRY_INTERVAL, None),
        Err(FetchError::RateLimited(secs)) => {
            let wait = Duration::from_secs(secs.max(OK_INTERVAL.as_secs()));
            (keep_stale(prev, "요청 한도 초과 (잠시 후 재시도)".into()), wait, Some(wait))
        }
    }
}

fn keep_stale(prev: &AiStatus, msg: String) -> AiStatus {
    match prev {
        AiStatus::Ok(u) => AiStatus::Ok(ProviderUsage { stale: true, ..u.clone() }),
        _ => AiStatus::Error(msg),
    }
}

/// AI 사용량 조회 스레드 진입점.
pub fn run(shared: Arc<Shared>) {
    let now = Instant::now();
    let providers: [Box<dyn Provider>; 3] =
        [Box::new(claude::Claude::new()), Box::new(codex::Codex), Box::new(cursor::Cursor)];
    let mut slots: Vec<Slot> = providers
        .into_iter()
        .map(|provider| Slot { provider, next_at: now, last_attempt: None, blocked_until: None })
        .collect();

    loop {
        let menu_open = shared.lock().menu_open;
        let screen_off = shared.screen_off.load(Ordering::Relaxed);

        if !screen_off {
            for (i, slot) in slots.iter_mut().enumerate() {
                let now = Instant::now();
                if !slot.due(now, menu_open) {
                    continue;
                }
                slot.last_attempt = Some(now);
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| slot.provider.fetch()))
                    .unwrap_or_else(|_| Err(FetchError::Transient("내부 오류".into())));

                let mut s = shared.lock();
                let (status, next, block) = merge(&s.ai[i], result);
                s.ai[i] = status;
                s.needs_update = true;
                drop(s);

                slot.next_at = Instant::now() + next;
                slot.blocked_until = block.map(|b| Instant::now() + b);
            }
        }

        // 다음 예정 시각까지 대기 (메뉴가 열리면 즉시 깨어남)
        let now = Instant::now();
        let wait = slots
            .iter()
            .map(|s| s.next_at.saturating_duration_since(now))
            .min()
            .unwrap_or(OK_INTERVAL)
            .clamp(Duration::from_secs(1), OK_INTERVAL);
        shared.ai.wait(wait.as_secs_f64());
    }
}
