//! AI 서비스(Claude Code / OpenAI Codex / Cursor) 사용량 조회.
//!
//! 각 앱이 로컬에 저장해 둔 로그인 토큰을 **읽기만** 해서 해당 서비스의 사용량 API 를 호출한다.
//! 토큰 갱신(refresh)은 하지 않는다: 갱신하면 원래 앱이 가진 토큰이 무효화될 수 있기 때문.
//! 토큰이 만료되면 원래 앱(claude / codex / Cursor)을 한 번 실행하면 다시 읽힌다.
//!
//! 주의: 세 API 모두 공개 문서가 없는 내부 엔드포인트라 예고 없이 바뀔 수 있다.

mod claude;
mod claude_desktop;
mod codex;
mod cursor;
mod http;
pub mod history;
pub mod time;
pub mod update;

use std::io::Read;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::notify::{self, AlertTracker};
use crate::state::{AiStatus, ProviderUsage, Shared};

/// 메뉴 표시 순서. `State::ai` 의 인덱스와 같다.
pub const PROVIDERS: [&str; 4] = ["Claude", "Codex", "Cursor", "Claude Desktop"];

/// 조회 실패 종류에 따라 표시와 재시도 간격이 달라진다.
#[derive(Debug)]
pub enum FetchError {
    /// 로그인 정보 없음 (앱 미설치/로그아웃) → 메뉴에서 숨김
    NotConfigured,
    /// 서버가 토큰을 거부 (401/403) → 사용자 조치 필요 메시지 표시
    Auth(String),
    /// 저장된 토큰의 만료 시각이 지남 → 원래 앱이 갱신하면 바로 반영되도록 로컬 파일만 자주 다시 본다
    Expired(String),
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
/// 토큰 만료 상태에서 저장소를 다시 읽는 간격 (네트워크 요청 없음)
const EXPIRED_INTERVAL: Duration = Duration::from_secs(60);
/// 깨어난 직후 이 시간 안에 네트워크 오류가 나면 짧게 다시 시도한다 (Wi-Fi 재연결 대기)
const AFTER_WAKE_WINDOW: Duration = Duration::from_secs(3 * 60);
const AFTER_WAKE_RETRY: Duration = Duration::from_secs(30);
/// 메뉴를 열었을 때, 마지막 시도가 이보다 오래됐으면 즉시 다시 조회.
/// 메뉴를 자주 열어도 서비스에 요청이 몰리지 않도록 (Claude 는 429 를 자주 준다) 2분으로 둔다.
const MENU_OPEN_REFRESH: Duration = Duration::from_secs(2 * 60);
/// 벽시계가 단조 시계보다 이만큼 더 흘렀으면 잠자기에서 깨어난 것으로 본다
const SLEEP_DETECT_SECS: i64 = 60;
/// 깨어난 뒤 조회까지 기다리는 시간 (Wi-Fi 재연결)
const AFTER_WAKE_DELAY: Duration = Duration::from_secs(15);

/// 사용자 홈 폴더 (macOS: $HOME, Windows: %USERPROFILE%)
pub(crate) fn home_dir() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    #[cfg(not(windows))]
    let home = std::env::var_os("HOME");
    home.filter(|h| !h.is_empty()).map(std::path::PathBuf::from)
}

#[cfg_attr(windows, allow(dead_code))]
pub(crate) struct CmdOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
}

/// 외부 명령을 시간 제한을 두고 실행한다. 시간이 지나면 종료시키고 None.
/// (`security` 가 Keychain 대화상자에서 응답을 기다리며 스레드를 무한정 붙잡는 것을 막는다.)
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn run_command(cmd: &mut Command, timeout: Duration) -> Option<CmdOutput> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    // 파이프 버퍼가 차서 자식이 멈추지 않도록 stdout 은 별도 스레드에서 읽는다.
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let stdout = reader.join().unwrap_or_default();
    Some(CmdOutput { status: status?, stdout })
}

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
        Ok(u) => (AiStatus::Ok(ProviderUsage { fetched_at: time::now_unix(), stale: false, stale_reason: None, ..u }), OK_INTERVAL, None),
        Err(FetchError::NotConfigured) => (AiStatus::NotConfigured, IDLE_INTERVAL, None),
        Err(FetchError::Auth(msg)) => (AiStatus::Error(msg), IDLE_INTERVAL, None),
        Err(FetchError::Expired(msg)) => (AiStatus::Error(msg), EXPIRED_INTERVAL, None),
        Err(FetchError::Transient(msg)) => (keep_stale(prev, msg), RETRY_INTERVAL, None),
        Err(FetchError::RateLimited(secs)) => {
            let wait = Duration::from_secs(secs.max(OK_INTERVAL.as_secs()));
            (keep_stale(prev, crate::i18n::t("요청 한도 초과 (잠시 후 재시도)", "Rate limited (retrying later)").into()), wait, Some(wait))
        }
    }
}

fn keep_stale(prev: &AiStatus, msg: String) -> AiStatus {
    match prev {
        AiStatus::Ok(u) => AiStatus::Ok(ProviderUsage { stale: true, stale_reason: Some(msg), ..u.clone() }),
        _ => AiStatus::Error(msg),
    }
}

/// AI 사용량 조회 스레드 진입점.
pub fn run(shared: Arc<Shared>) {
    #[cfg(target_os = "macos")]
    crate::ffi::set_current_thread_utility_qos();
    let now = Instant::now();
    let providers: [Box<dyn Provider>; 4] = [
        Box::new(claude::Claude::new()),
        Box::new(codex::Codex),
        Box::new(cursor::Cursor),
        Box::new(claude_desktop::ClaudeDesktop::new(&shared)),
    ];
    let mut slots: Vec<Slot> = providers
        .into_iter()
        .map(|provider| Slot { provider, next_at: now, last_attempt: None, blocked_until: None })
        .collect();
    let mut alerts = AlertTracker::load();
    let mut history = history::UsageHistory::default();
    // 잠자기 감지용: Instant 는 macOS 잠자기 동안 멈추고 벽시계는 흐른다.
    let mut last_wall = time::now_unix();
    let mut last_mono = Instant::now();
    let mut woke_from_sleep = false;
    let mut woke_at: Option<Instant> = None;
    // Claude Desktop 조회 설정이 바뀌면(켜짐 · 꺼짐 모두) 그 슬롯을 바로 다시 조회한다.
    // 꺼지면 provider 가 네트워크 없이 NotConfigured 를 돌려줘 줄이 바로 사라진다.
    let cd_index = PROVIDERS.iter().position(|p| *p == "Claude Desktop");
    let mut cd_enabled = shared.claude_desktop.load(Ordering::Relaxed);
    let mut updates = update::Checker::new();

    loop {
        let menu_open = shared.lock().menu_open;
        // 메뉴가 열려 있으면 화면은 분명히 켜져 있다 (깨어남 알림을 놓쳤을 때의 안전장치).
        let screen_off = shared.screen_off.load(Ordering::Relaxed) && !menu_open;

        let cd_now = shared.claude_desktop.load(Ordering::Relaxed);
        if cd_now != cd_enabled {
            if let Some(slot) = cd_index.and_then(|i| slots.get_mut(i)) {
                slot.next_at = Instant::now();
                slot.blocked_until = None;
            }
        }
        cd_enabled = cd_now;

        let (wall, mono) = (time::now_unix(), Instant::now());
        let slept = (wall - last_wall) - mono.duration_since(last_mono).as_secs() as i64;
        (last_wall, last_mono) = (wall, mono);
        // 화면이 꺼진 채 잠깐 깨어난 경우(Power Nap 등)를 놓치지 않도록, 화면이 켜질 때까지 기억해 둔다.
        woke_from_sleep |= slept > SLEEP_DETECT_SECS;
        if woke_from_sleep && !screen_off {
            woke_from_sleep = false;
            woke_at = Some(mono);
            // 깨어난 직후: 몇 시간 전 값이 남아 있으므로 네트워크가 붙을 시간을 두고 곧 다시 조회
            for slot in &mut slots {
                if slot.blocked_until.is_none_or(|b| mono >= b) {
                    slot.next_at = slot.next_at.min(mono + AFTER_WAKE_DELAY);
                }
            }
        }

        if !screen_off {
            for (i, slot) in slots.iter_mut().enumerate() {
                let now = Instant::now();
                if !slot.due(now, menu_open) {
                    continue;
                }
                slot.last_attempt = Some(now);
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| slot.provider.fetch()))
                    .unwrap_or_else(|_| Err(FetchError::Transient(crate::i18n::t("내부 오류", "Internal error").into())))
                    .map(|mut u| {
                        history.record(PROVIDERS[i], &mut u, time::now_unix());
                        u
                    });

                let transient = matches!(result, Err(FetchError::Transient(_)));
                let mut s = shared.lock();
                let (status, mut next, block) = merge(&s.ai[i], result);
                if transient && woke_at.is_some_and(|w| now.duration_since(w) < AFTER_WAKE_WINDOW) {
                    next = AFTER_WAKE_RETRY;
                }
                // 새로 받은 값으로만 경고 판단 (이전 값 유지 중이면 stale 이라 건너뜀)
                let pending = match &status {
                    AiStatus::Ok(u) => alerts.check(
                        PROVIDERS[i],
                        u,
                        notify::preset_thresholds(shared.alert_preset.load(Ordering::Relaxed)),
                    ),
                    _ => Vec::new(),
                };
                s.ai[i] = status;
                s.needs_update = true;
                drop(s);

                if !pending.is_empty() {
                    alerts.save();
                    if shared.ai_alerts.load(Ordering::Relaxed) {
                        pending.iter().for_each(notify::send);
                    }
                }

                slot.next_at = Instant::now() + next;
                slot.blocked_until = block.map(|b| Instant::now() + b);
            }
            updates.tick(&shared);
        }

        // 다음 예정 시각까지 대기 (메뉴가 열리거나 화면이 켜지면 즉시 깨어남).
        // 화면이 꺼져 있으면 예정 시각이 지났어도 조회하지 않으므로 길게 잔다.
        let now = Instant::now();
        let wait = if screen_off {
            OK_INTERVAL
        } else {
            slots
            .iter()
            .map(|s| s.next_at.saturating_duration_since(now))
            .chain(updates.secs_until_due().map(Duration::from_secs))
            .min()
            .unwrap_or(OK_INTERVAL)
            .clamp(Duration::from_secs(1), OK_INTERVAL)
        };
        shared.ai.wait(wait.as_secs_f64());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_failure_keeps_value_with_reason() {
        let prev = AiStatus::Ok(ProviderUsage { fetched_at: 100, ..Default::default() });
        let (status, next, _) = merge(&prev, Err(FetchError::Transient("네트워크 오류".into())));
        let AiStatus::Ok(u) = status else { panic!("stale value expected") };
        assert!(u.stale);
        assert_eq!(u.fetched_at, 100);
        assert_eq!(u.stale_reason.as_deref(), Some("네트워크 오류"));
        assert_eq!(next, RETRY_INTERVAL);

        // 다음 성공에서 사유가 지워진다
        let (status, _, _) = merge(&AiStatus::Ok(u), Ok(ProviderUsage::default()));
        let AiStatus::Ok(u) = status else { panic!("ok expected") };
        assert!(!u.stale && u.stale_reason.is_none());
    }
}
