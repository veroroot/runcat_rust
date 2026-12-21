//! Windows 지표 수집 스레드: CPU · 메모리 · 디스크(C:) · 네트워크 · 배터리 · 상위 프로세스 · Ollama.
//!
//! 트레이 메뉴는 열려 있는지 알 수 없으므로 항상 같은 주기로 잰다.
//! (전원 연결 1초, 배터리 2초. 프로세스 · Ollama 는 3회마다, 디스크는 30회마다)
//! GPU 는 성능 카운터(`gpu.rs`)로 잰다. CPU 온도 · 팬은 Windows 표준 방법이 없어 지원하지 않는다.

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

use sysinfo::{Disks, Networks, System};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

use crate::metrics::ollama;
use crate::metrics::process::{self, OllamaTracker};
use crate::notify::{self, SystemAlerts};
use super::gpu::GpuReader;
use crate::state::{BatteryView, DiskStats, GpuStats, NetStats, OllamaDetails, Shared};

const TOP_N: usize = 3;
const DETAILS_CACHE_MAX: usize = 8;
const GB: f64 = 1024.0 * 1024.0 * 1024.0;

pub fn run(shared: Arc<Shared>) {
    let mut c = Collector::new();
    loop {
        let interval = catch_unwind(AssertUnwindSafe(|| c.tick(&shared))).unwrap_or(2.0);
        shared.collector.wait(interval);
    }
}

struct Collector {
    sys: System,
    disks: Disks,
    nets: Networks,
    net_at: Instant,
    gpu: Option<GpuReader>,
    ollama_tracker: OllamaTracker,
    details_cache: HashMap<String, Option<OllamaDetails>>,
    sys_alerts: SystemAlerts,
    counter: u64,
}

impl Collector {
    fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_usage();
        Self {
            sys,
            disks: Disks::new_with_refreshed_list(),
            nets: Networks::new_with_refreshed_list(),
            net_at: Instant::now(),
            gpu: GpuReader::new(),
            ollama_tracker: OllamaTracker::default(),
            details_cache: HashMap::new(),
            sys_alerts: SystemAlerts::default(),
            counter: 0,
        }
    }

    fn tick(&mut self, shared: &Shared) -> f64 {
        self.sys.refresh_cpu_usage();
        let cpu = self.sys.global_cpu_usage() as f64;
        self.sys.refresh_memory();
        let total = self.sys.total_memory() as f64;
        let mem = if total > 0.0 {
            ((total - self.sys.available_memory() as f64) / total * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        let net = self.network();
        let gpu = self.gpu.as_mut().map_or(0.0, GpuReader::read);
        let bat = (self.counter % 5 == 0).then(battery).flatten();
        let disk = (self.counter % 30 == 0).then(|| self.disk()).flatten();

        let periodic = self.counter % 3 == 0;
        let (mut top, mut ol_api, mut ol_details, mut ol_proc) = (None, None, None, None);
        if periodic {
            process::refresh(&mut self.sys);
            top = Some(process::top(&self.sys, TOP_N));
            ol_api = ollama::running_model(process::ollama_seen(&self.sys));
            if let Some(api) = &ol_api {
                if !self.details_cache.contains_key(&api.model) {
                    if self.details_cache.len() >= DETAILS_CACHE_MAX {
                        self.details_cache.clear();
                    }
                    self.details_cache.insert(api.model.clone(), ollama::model_details(&api.model));
                }
                ol_details = self.details_cache.get(&api.model).cloned().flatten();
                let has_new = self.ollama_tracker.update(&self.sys);
                ol_proc = if has_new { None } else { self.ollama_tracker.stats(&self.sys) };
            } else {
                self.ollama_tracker.reset();
            }
        }

        let plugged = {
            let mut s = shared.lock();
            s.cpu = cpu;
            s.mem = mem;
            s.net = net;
            s.gpu = GpuStats { device: gpu.round() as i64, ..GpuStats::default() };
            if let Some(d) = disk {
                s.disk = d;
            }
            if bat.is_some() || self.counter == 0 {
                s.bat = bat;
            }
            if periodic {
                if let Some(t) = top {
                    s.top = t;
                }
                s.ollama_api = ol_api;
                s.ollama_details = ol_details;
                s.ollama_proc = ol_proc;
            }
            s.history.push(cpu, gpu, mem);
            s.needs_update = true;
            s.bat.as_ref().map(|b| (b.pct, b.plugged))
        };

        // 배터리 부족 알림 (CPU 온도는 Windows 에서 읽지 않는다)
        if self.counter % 10 == 0 && shared.sys_alerts.load(Ordering::Relaxed) {
            if let Some(alert) = plugged.and_then(|(pct, p)| self.sys_alerts.check_battery(pct, p)) {
                notify::send(&alert);
            }
        }

        self.counter += 1;
        match plugged {
            Some((_, false)) => 2.0,
            _ => 1.0,
        }
    }

    /// 지난 측정 이후 받은 · 보낸 양으로 속도를 구한다. 가장 많이 쓴 인터페이스 이름을 보여 준다.
    fn network(&mut self) -> NetStats {
        self.nets.refresh(true);
        let secs = self.net_at.elapsed().as_secs_f64().max(0.2);
        self.net_at = Instant::now();
        let (mut down, mut up, mut best, mut best_bytes) = (0u64, 0u64, String::new(), 0u64);
        for (name, data) in self.nets.iter() {
            if name.to_lowercase().contains("loopback") {
                continue;
            }
            let (rx, tx) = (data.received(), data.transmitted());
            down += rx;
            up += tx;
            if rx + tx > best_bytes || best.is_empty() && data.total_received() > 0 {
                best_bytes = rx + tx;
                best = name.clone();
            }
        }
        NetStats { down_kb: down as f64 / 1024.0 / secs, up_kb: up as f64 / 1024.0 / secs, iface: best }
    }

    /// 시스템 드라이브 (보통 C:)
    fn disk(&mut self) -> Option<DiskStats> {
        self.disks.refresh(true);
        let sys_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_uppercase();
        let d = self
            .disks
            .iter()
            .find(|d| d.mount_point().to_string_lossy().to_uppercase().starts_with(&sys_drive))
            .or_else(|| self.disks.iter().next())?;
        let total = d.total_space() as f64;
        if total <= 0.0 {
            return None;
        }
        let used = total - d.available_space() as f64;
        Some(DiskStats { used_gb: used / GB, total_gb: total / GB, pct: used / total * 100.0 })
    }
}

/// 배터리가 없으면(데스크톱) None.
fn battery() -> Option<BatteryView> {
    let mut st: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    if unsafe { GetSystemPowerStatus(&mut st) } == 0 {
        return None;
    }
    // BatteryFlag 128 = 배터리 없음, 255 = 알 수 없음
    if st.BatteryFlag & 128 != 0 || st.BatteryFlag == 255 || st.BatteryLifePercent > 100 {
        return None;
    }
    let plugged = st.ACLineStatus == 1;
    let pct = st.BatteryLifePercent as f64;
    let remain = if plugged {
        if st.BatteryFlag & 8 != 0 {
            crate::i18n::t("충전 중", "Charging").to_string()
        } else {
            crate::i18n::t("전원 연결됨", "Plugged in").to_string()
        }
    } else if st.BatteryLifeTime != u32::MAX {
        let mins = st.BatteryLifeTime / 60;
        crate::tr!("{}시간 {}분 남음", "{}h {}m left", mins / 60, mins % 60)
    } else {
        crate::i18n::t("배터리 사용 중", "On battery").to_string()
    };
    Some(BatteryView { pct, plugged, remain })
}
