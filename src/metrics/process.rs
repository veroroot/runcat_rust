//! 프로세스 기반 지표: 상위 CPU/메모리 소비자, Ollama 프로세스 자원.

use std::collections::HashSet;

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::state::{OllamaProc, TopStats};

const MB: f64 = 1024.0 * 1024.0;

/// 전체 프로세스의 CPU/메모리를 갱신한다. CPU % 는 직전 refresh 와의 델타.
pub fn refresh(sys: &mut System) {
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cpu().with_memory(),
    );
}

pub fn top(sys: &System, n: usize) -> TopStats {
    let mut rows: Vec<(String, f64, f64)> = sys
        .processes()
        .values()
        .map(|p| (p.name().to_string_lossy().into_owned(), p.cpu_usage() as f64, p.memory() as f64 / MB))
        .collect();

    rows.sort_by(|a, b| b.1.total_cmp(&a.1));
    let cpu = rows.iter().take(n).map(|r| (r.0.clone(), r.1)).collect();
    rows.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mem = rows.iter().take(n).map(|r| (r.0.clone(), r.2)).collect();
    TopStats { cpu, mem }
}

/// 이름에 "ollama" 가 들어간 프로세스 추적.
#[derive(Default)]
pub struct OllamaTracker {
    pids: HashSet<Pid>,
}

impl OllamaTracker {
    pub fn reset(&mut self) {
        self.pids.clear();
    }

    /// 최신 프로세스 목록으로 PID 집합을 갱신. 새 프로세스가 생겼으면 true
    /// (새 프로세스의 CPU % 는 아직 유효하지 않으므로 이번 회차는 표시하지 않는다).
    pub fn update(&mut self, sys: &System) -> bool {
        let current: HashSet<Pid> = sys
            .processes()
            .iter()
            .filter(|(_, p)| p.name().to_string_lossy().to_lowercase().contains("ollama"))
            .map(|(pid, _)| *pid)
            .collect();
        let has_new = current.iter().any(|p| !self.pids.contains(p));
        self.pids = current;
        has_new
    }

    /// 합산 CPU % 와 메모리를 가장 많이 쓰는 프로세스의 RSS.
    pub fn stats(&self, sys: &System) -> Option<OllamaProc> {
        let mut total_cpu = 0.0;
        let mut best_mem: Option<u64> = None;
        for pid in &self.pids {
            if let Some(p) = sys.process(*pid) {
                total_cpu += p.cpu_usage() as f64;
                let m = p.memory();
                if best_mem.map_or(true, |b| m > b) {
                    best_mem = Some(m);
                }
            }
        }
        best_mem.filter(|m| *m > 0).map(|m| OllamaProc { total_cpu, mem_mb: m as f64 / MB })
    }
}
