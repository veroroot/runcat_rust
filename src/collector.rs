//! 백그라운드 수집 스레드 (원본 `_stats_loop` 포팅).
//!
//! - 메뉴가 닫혀 있으면 아이콘 속도 결정용 CPU/GPU 만 수집 (전력 절감).
//! - 메뉴가 열리면 즉시 깨어나 전체 지표를 수집.
//! - 화면 꺼짐 시 15초, 배터리 사용 시 2초, 그 외 1초 주기.

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sysinfo::System;

use crate::metrics::battery::{self, ChargerCache};
use crate::metrics::gpu::GpuReader;
use crate::metrics::network::NetMeter;
use crate::metrics::process::{self, OllamaTracker};
use crate::metrics::smc::Smc;
use crate::metrics::thermal::ThermalReader;
use crate::notify::{self, SystemAlerts};
use crate::metrics::{disk, ollama};
use crate::state::{BatteryView, OllamaDetails, Shared};

const SCREEN_OFF_STATS_INTERVAL: f64 = 15.0;
const TOP_N: usize = 3;
/// 고온 · 배터리 부족 검사 주기
const SYS_ALERT_INTERVAL: Duration = Duration::from_secs(10);
const DETAILS_CACHE_MAX: usize = 8;

pub struct Collector {
    sys: System,
    gpu: GpuReader,
    smc: Smc,
    thermal: ThermalReader,
    net: NetMeter,
    charger: ChargerCache,
    ollama_tracker: OllamaTracker,
    details_cache: HashMap<String, Option<OllamaDetails>>,
    counter: u64,
    close_counter: u64,
    sys_alerts: SystemAlerts,
    /// 마지막 고온 · 배터리 검사 시각
    sys_checked: Option<Instant>,
    need_top_collect: bool,
    ollama_loaded: bool,
}

impl Collector {
    pub fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_usage();
        Self {
            sys,
            gpu: GpuReader::new(),
            smc: Smc::new(),
            thermal: ThermalReader::new(),
            net: NetMeter::default(),
            charger: ChargerCache::default(),
            ollama_tracker: OllamaTracker::default(),
            details_cache: HashMap::new(),
            counter: 0,
            close_counter: 0,
            sys_alerts: SystemAlerts::default(),
            sys_checked: None,
            need_top_collect: false,
            ollama_loaded: false,
        }
    }

    fn cpu(&mut self) -> f64 {
        self.sys.refresh_cpu_usage();
        self.sys.global_cpu_usage() as f64
    }

    /// psutil.virtual_memory().percent 와 동일: (total - available) / total.
    fn mem(&mut self) -> f64 {
        self.sys.refresh_memory();
        let total = self.sys.total_memory() as f64;
        if total <= 0.0 {
            return 0.0;
        }
        let avail = self.sys.available_memory() as f64;
        ((total - avail) / total * 100.0).clamp(0.0, 100.0)
    }

    /// 한 번 수집하고 다음 대기 시간(초)을 반환.
    fn tick(&mut self, shared: &Shared) -> f64 {
        let (menu_open, plugged, just_opened) = {
            let mut s = shared.lock();
            let j = s.menu_just_opened;
            s.menu_just_opened = false;
            (s.menu_open, s.bat.as_ref().map_or(true, |b| b.plugged), j)
        };

        let interval = if shared.screen_off.load(Ordering::Relaxed) {
            SCREEN_OFF_STATS_INTERVAL
        } else if !plugged {
            2.0
        } else {
            1.0
        };

        if !menu_open {
            self.collect_minimal(shared);
        } else {
            self.collect_full(shared, plugged, just_opened);
        }
        self.check_system_alerts(shared);
        interval
    }

    /// 10초마다 CPU 온도를 읽어 상태에 기록하고(상태 색 러너용),
    /// 설정이 켜져 있으면 고온 · 배터리 부족 알림을 보낸다. 화면이 꺼져 있으면 건너뛴다.
    fn check_system_alerts(&mut self, shared: &Shared) {
        if shared.screen_off.load(Ordering::Relaxed) {
            return;
        }
        if self.sys_checked.is_some_and(|t| t.elapsed() < SYS_ALERT_INTERVAL) {
            return;
        }
        self.sys_checked = Some(Instant::now());

        // 메뉴가 닫혀 있으면 온도를 읽지 않으므로 여기서 직접 읽는다 (센서 목록은 캐시됨).
        let thermal = self.thermal.read();
        let temp = thermal.cpu_temp;
        let bat = {
            let mut s = shared.lock();
            if thermal.cpu_temp > 0.0 {
                s.thermal = thermal;
            }
            s.bat.as_ref().map(|b| (b.pct, b.plugged))
        };
        if !shared.sys_alerts.load(Ordering::Relaxed) {
            return;
        }

        let mut alerts = Vec::new();
        alerts.extend(self.sys_alerts.check_temp(temp, crate::ai::time::now_unix()));
        if let Some((pct, plugged)) = bat {
            alerts.extend(self.sys_alerts.check_battery(pct, plugged));
        }
        alerts.iter().for_each(notify::send);
    }

    /// 메뉴 닫힘: 아이콘 애니메이션 속도용 CPU/GPU + 가끔 배터리 상태.
    fn collect_minimal(&mut self, shared: &Shared) {
        self.need_top_collect = false;
        let cpu = self.cpu();
        // 메모리는 그래프와 메뉴 막대 지표에 쓰이므로 닫혀 있어도 읽는다 (가벼운 호출).
        let mem = self.mem();
        let gpu = self.gpu.read();
        // 메뉴 막대에 네트워크 속도를 표시할 때만 측정
        let net = shared.net_in_bar.load(Ordering::Relaxed).then(|| self.net.sample());
        let bat = (self.close_counter % 30 == 0).then(battery::read).flatten();
        self.close_counter += 1;

        let mut s = shared.lock();
        if let Some(b) = bat {
            match s.bat.as_mut() {
                Some(v) => {
                    v.pct = b.pct;
                    v.plugged = b.plugged;
                }
                None => {
                    s.bat = Some(BatteryView { pct: b.pct, plugged: b.plugged, remain: "--".into() })
                }
            }
        }
        s.cpu = cpu;
        s.mem = mem;
        s.gpu = gpu;
        if let Some(n) = net {
            s.net = n;
        }
        s.history.push(cpu, gpu.device as f64, mem);
    }

    /// 메뉴 열림: 전체 지표 수집.
    fn collect_full(&mut self, shared: &Shared, plugged: bool, just_opened: bool) {
        if just_opened {
            self.net.reset();
        }
        let cpu = self.cpu();
        let mem = self.mem();
        let gpu = self.gpu.read();
        let net = self.net.sample();

        let ollama_freq = if plugged { 3 } else { 6 };
        let periodic = just_opened || self.need_top_collect || self.counter % ollama_freq == 0;

        let mut bat = None;
        let mut thermal = None;
        let mut fans = None;
        let mut top = None;
        let mut ol_api = None;
        let mut ol_details = None;
        let mut procs_refreshed = false;

        if periodic {
            bat = self.charger.view();
            thermal = Some(self.thermal.read());
            fans = Some(self.smc.fans());

            process::refresh(&mut self.sys);
            procs_refreshed = true;
            ol_api = ollama::running_model(process::ollama_seen(&self.sys));
            let t = process::top(&self.sys, TOP_N);
            if just_opened {
                // 처음 열었을 때의 CPU % 는 오랜 구간의 평균이므로 버리고 다음 회차에 다시 수집
                self.need_top_collect = true;
            } else {
                top = Some(t);
                self.need_top_collect = false;
            }

            if let Some(api) = &ol_api {
                if !self.details_cache.contains_key(&api.model) {
                    if self.details_cache.len() >= DETAILS_CACHE_MAX {
                        self.details_cache.clear();
                    }
                    self.details_cache.insert(api.model.clone(), ollama::model_details(&api.model));
                }
                ol_details = self.details_cache.get(&api.model).cloned().flatten();
            }
            self.ollama_loaded = ol_api.is_some();
        }

        // Ollama 프로세스 CPU/메모리 (모델이 로드된 경우에만)
        let (ol_proc, ol_proc_checked) = if self.ollama_loaded {
            if !procs_refreshed {
                process::refresh(&mut self.sys);
            }
            let has_new = self.ollama_tracker.update(&self.sys);
            if just_opened || has_new {
                (None, false)
            } else {
                (self.ollama_tracker.stats(&self.sys), true)
            }
        } else {
            self.ollama_tracker.reset();
            (None, true)
        };

        let disk = (just_opened || self.counter % 60 == 0).then(disk::read);

        let mut s = shared.lock();
        s.cpu = cpu;
        s.mem = mem;
        s.gpu = gpu;
        s.net = net;
        if ol_proc_checked {
            s.ollama_proc = ol_proc;
        }
        if bat.is_some() {
            s.bat = bat;
        }
        if periodic {
            s.ollama_api = ol_api;
            s.ollama_details = ol_details;
        }
        if let Some(t) = top {
            s.top = t;
        }
        if let Some(t) = thermal {
            s.thermal = t;
        }
        if let Some(f) = fans {
            s.fans = f;
        }
        if let Some(d) = disk {
            s.disk = d;
        }
        s.history.push(cpu, gpu.device as f64, mem);
        s.needs_update = true;
        drop(s);

        self.counter += 1;
    }
}

/// 수집 스레드 진입점. 한 회차에서 패닉이 나도 루프는 계속된다.
pub fn run(shared: Arc<Shared>) {
    crate::ffi::set_current_thread_utility_qos();
    let mut collector = Collector::new();
    loop {
        let interval = match catch_unwind(AssertUnwindSafe(|| collector.tick(&shared))) {
            Ok(i) => i,
            Err(_) => {
                eprintln!("traypaws: collector tick panicked; continuing");
                1.0
            }
        };
        shared.collector.wait(interval);
    }
}
