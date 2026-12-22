//! 수집 스레드와 메인(UI) 스레드가 공유하는 상태.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

pub const HISTORY_LEN: usize = 60;

#[derive(Clone, Copy, Default, Debug)]
pub struct GpuStats {
    pub device: i64,
    pub renderer: i64,
    pub tiler: i64,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct DiskStats {
    pub used_gb: f64,
    pub total_gb: f64,
    pub pct: f64,
}

#[derive(Clone, Default, Debug)]
pub struct NetStats {
    pub up_kb: f64,
    pub down_kb: f64,
    pub iface: String,
}

#[derive(Clone, Default, Debug)]
pub struct BatteryView {
    pub pct: f64,
    pub plugged: bool,
    /// "충전 중: 65W" / "3시간 12분 남음" 등 (충전기 와트 포함)
    pub remain: String,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Thermal {
    pub cpu_temp: f64,
    pub gpu_temp: f64,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Fan {
    pub rpm: f64,
    pub max_rpm: f64,
}

#[derive(Clone, Default, Debug)]
pub struct TopStats {
    /// (프로세스명, CPU %, PID)
    pub cpu: Vec<(String, f64, u32)>,
    /// (프로세스명, RSS MB, PID)
    pub mem: Vec<(String, f64, u32)>,
}

#[derive(Clone, Default, Debug)]
pub struct OllamaApi {
    pub name: String,
    pub model: String,
    pub vram_gb: f64,
    pub size_gb: f64,
    pub context: u64,
    pub offload_pct: f64,
}

#[derive(Clone, Default, Debug)]
pub struct OllamaDetails {
    pub arch: String,
    pub layers: u64,
    pub params: String,
    pub quant: String,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct OllamaProc {
    pub total_cpu: f64,
    pub mem_mb: f64,
}

#[derive(Clone, Debug)]
pub struct History {
    pub cpu: VecDeque<f64>,
    pub gpu: VecDeque<f64>,
    pub mem: VecDeque<f64>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            cpu: VecDeque::from(vec![0.0; HISTORY_LEN]),
            gpu: VecDeque::from(vec![0.0; HISTORY_LEN]),
            mem: VecDeque::from(vec![0.0; HISTORY_LEN]),
        }
    }
}

impl History {
    pub fn push(&mut self, cpu: f64, gpu: f64, mem: f64) {
        for (q, v) in [(&mut self.cpu, cpu), (&mut self.gpu, gpu), (&mut self.mem, mem)] {
            if q.len() >= HISTORY_LEN {
                q.pop_front();
            }
            q.push_back(v);
        }
    }
}

/// 한도 하나 (예: Claude 5시간 창).
#[derive(Clone, Default, Debug)]
pub struct UsageBar {
    pub label: String,
    /// 사용률 0~100
    pub pct: f64,
    /// 리셋 시각 (unix 초)
    pub reset_at: Option<i64>,
    /// 부가 정보 (예: "$7.00 / $20.00")
    pub extra: Option<String>,
}

#[derive(Clone, Default, Debug)]
pub struct ProviderUsage {
    pub plan: Option<String>,
    pub bars: Vec<UsageBar>,
    pub notes: Vec<String>,
    /// 마지막 조회가 실패해 이전 값을 보여주는 중
    pub stale: bool,
    /// stale 일 때 마지막 실패 사유 (예: "네트워크 오류")
    pub stale_reason: Option<String>,
    /// 이 값을 받아온 시각 (unix 초)
    pub fetched_at: i64,
    /// 한도별 소진 예상 시각 (bars 와 같은 순서; 리셋 전에 소진되지 않으면 None)
    pub forecast: Vec<Option<i64>>,
    /// 첫 번째 한도의 최근 사용률 기록 (시각, %)
    pub trend: Vec<(i64, f64)>,
}

impl ProviderUsage {
    /// 이전 값을 보여주는 중일 때의 안내. `ago` 는 "4분 전" 같은 받아온 시각 표시.
    pub fn stale_text(&self, ago: &str) -> String {
        match &self.stale_reason {
            Some(r) => crate::tr!("갱신 실패: {r} · {ago} 값", "update failed: {r} · from {ago}"),
            None => crate::tr!("갱신 실패 · {ago} 값", "update failed · from {ago}"),
        }
    }
}

#[derive(Clone, Default, Debug)]
pub enum AiStatus {
    /// 로그인 정보 없음 → 메뉴에서 숨김
    #[default]
    NotConfigured,
    Ok(ProviderUsage),
    Error(String),
}

#[derive(Clone, Default, Debug)]
pub struct State {
    pub cpu: f64,
    pub mem: f64,
    pub gpu: GpuStats,
    pub disk: DiskStats,
    pub net: NetStats,
    pub bat: Option<BatteryView>,
    pub thermal: Thermal,
    pub fans: Vec<Fan>,
    pub top: TopStats,
    pub ollama_api: Option<OllamaApi>,
    pub ollama_details: Option<OllamaDetails>,
    pub ollama_proc: Option<OllamaProc>,
    pub history: History,
    /// AI 서비스 사용량 (`ai::PROVIDERS` 순서)
    pub ai: [AiStatus; 4],
    /// GitHub 에 지금보다 새 버전이 있으면 "0.3.8" 형태 (`ai::update`)
    pub update: Option<String>,
    /// 마지막 새 버전 확인 결과 (설정 창에 표시)
    pub update_status: TaskStatus,
    /// 마지막 테스트 알림 · 새 버전 알림의 전송 결과 (설정 창에 표시)
    pub notify_status: TaskStatus,

    pub menu_open: bool,
    pub menu_just_opened: bool,
    pub needs_update: bool,
}

/// 설정 창에서 누른 작업(업데이트 확인 · 테스트 알림)의 진행 상태와 보여 줄 문구.
#[derive(Clone, Default, Debug, PartialEq)]
pub enum TaskStatus {
    #[default]
    Idle,
    Pending,
    Done(String),
    Failed(String),
}

impl TaskStatus {
    /// (문구, 실패인지). 보여 줄 것이 없으면 빈 문자열.
    pub fn text(&self) -> (&str, bool) {
        match self {
            Self::Idle => ("", false),
            Self::Pending => (crate::i18n::t("진행 중…", "Working…"), false),
            Self::Done(s) => (s.as_str(), false),
            Self::Failed(s) => (s.as_str(), true),
        }
    }
}

/// threading.Event 와 같은 깨우기 신호.
#[derive(Default)]
pub struct Signal {
    flag: Mutex<bool>,
    cv: Condvar,
}

impl Signal {
    pub fn wake(&self) {
        let mut f = self.flag.lock().unwrap_or_else(|e| e.into_inner());
        *f = true;
        self.cv.notify_all();
    }

    /// 최대 `secs` 초 대기하거나 wake() 될 때까지 대기 (Event.wait + clear).
    pub fn wait(&self, secs: f64) {
        let mut f = self.flag.lock().unwrap_or_else(|e| e.into_inner());
        if !*f {
            f = self
                .cv
                .wait_timeout(f, Duration::from_secs_f64(secs))
                .map(|(g, _)| g)
                .unwrap_or_else(|e| e.into_inner().0);
        }
        *f = false;
    }
}

#[derive(Default)]
pub struct Shared {
    pub state: Mutex<State>,
    pub screen_off: AtomicBool,
    /// 시스템 지표 수집 스레드 깨우기
    pub collector: Signal,
    /// AI 사용량 조회 스레드 깨우기
    pub ai: Signal,
    /// 설정: AI 사용량 경고 알림 (메인 스레드가 설정, AI 스레드가 읽음)
    pub ai_alerts: AtomicBool,
    /// 설정: 메뉴 막대에 네트워크 속도 표시 → 메뉴가 닫혀 있어도 네트워크를 측정
    pub net_in_bar: AtomicBool,
    /// 설정: AI 사용량 경고 기준 (notify::ALERT_PRESETS 번호)
    pub alert_preset: AtomicUsize,
    /// 설정: CPU 고온 · 배터리 부족 알림
    pub sys_alerts: AtomicBool,
    /// 설정: Claude Desktop 로그인으로도 사용량 조회 (기본 꺼짐)
    pub claude_desktop: AtomicBool,
    /// 설정: 새 버전 확인 (하루 1번, 기본 켜짐)
    pub update_check: AtomicBool,
    /// 설정 창의 "지금 확인" 을 누름 (AI 스레드가 읽고 지운다)
    pub update_now: AtomicBool,
}

impl Shared {
    pub fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        // 다른 스레드가 패닉해도 상태는 계속 사용한다.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}
