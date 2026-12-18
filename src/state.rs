//! 수집 스레드와 메인(UI) 스레드가 공유하는 상태.

use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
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
    pub remain: String,
    pub watts: i64,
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
    /// (프로세스명, CPU %)
    pub cpu: Vec<(String, f64)>,
    /// (프로세스명, RSS MB)
    pub mem: Vec<(String, f64)>,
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
}

impl Default for History {
    fn default() -> Self {
        Self {
            cpu: VecDeque::from(vec![0.0; HISTORY_LEN]),
            gpu: VecDeque::from(vec![0.0; HISTORY_LEN]),
        }
    }
}

impl History {
    pub fn push(&mut self, cpu: f64, gpu: f64) {
        for (q, v) in [(&mut self.cpu, cpu), (&mut self.gpu, gpu)] {
            if q.len() >= HISTORY_LEN {
                q.pop_front();
            }
            q.push_back(v);
        }
    }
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

    pub menu_open: bool,
    pub menu_just_opened: bool,
    pub needs_update: bool,
}

#[derive(Default)]
pub struct Shared {
    pub state: Mutex<State>,
    pub screen_off: AtomicBool,
    wake_flag: Mutex<bool>,
    wake_cv: Condvar,
}

impl Shared {
    pub fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        // 다른 스레드가 패닉해도 상태는 계속 사용한다.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 수집 스레드를 즉시 깨운다 (threading.Event.set 대응).
    pub fn wake(&self) {
        let mut f = self.wake_flag.lock().unwrap_or_else(|e| e.into_inner());
        *f = true;
        self.wake_cv.notify_all();
    }

    /// 최대 `secs` 초 대기하거나 wake() 될 때까지 대기 (Event.wait + clear 대응).
    pub fn wait(&self, secs: f64) {
        let mut f = self.wake_flag.lock().unwrap_or_else(|e| e.into_inner());
        if !*f {
            f = self
                .wake_cv
                .wait_timeout(f, Duration::from_secs_f64(secs))
                .map(|(g, _)| g)
                .unwrap_or_else(|e| e.into_inner().0);
        }
        *f = false;
    }
}
