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
    let mut rows: Vec<(String, f64, f64, u32)> = sys
        .processes()
        .iter()
        .map(|(pid, p)| {
            (p.name().to_string_lossy().into_owned(), p.cpu_usage() as f64, p.memory() as f64 / MB, pid.as_u32())
        })
        .collect();

    rows.sort_by(|a, b| b.1.total_cmp(&a.1));
    let cpu = rows.iter().take(n).map(|r| (r.0.clone(), r.1, r.3)).collect();
    rows.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mem = rows.iter().take(n).map(|r| (r.0.clone(), r.2, r.3)).collect();
    TopStats { cpu, mem }
}

fn is_ollama(p: &sysinfo::Process) -> bool {
    p.name().to_string_lossy().to_lowercase().contains("ollama")
}

/// 프로세스 목록에 ollama 가 있는지 (최근 refresh 기준)
pub fn ollama_seen(sys: &System) -> bool {
    sys.processes().values().any(is_ollama)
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
            .filter(|(_, p)| is_ollama(p))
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

#[cfg(target_os = "macos")]
extern "C" {
    /// libproc (libSystem): PID 의 프로세스 이름
    fn proc_name(pid: libc::c_int, buffer: *mut libc::c_void, buffersize: u32) -> libc::c_int;
}

#[cfg(target_os = "macos")]
fn name_of(pid: u32) -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: buf 는 크기를 넘겨준 유효한 버퍼.
    let n = unsafe { proc_name(pid as libc::c_int, buf.as_mut_ptr().cast(), buf.len() as u32) };
    (n > 0).then(|| String::from_utf8_lossy(&buf[..n as usize]).into_owned())
}

/// 프로세스에 SIGTERM 을 보낸다. 그 사이 PID 가 다른 프로세스로 바뀌었으면 보내지 않는다.
#[cfg(target_os = "macos")]
pub fn terminate(pid: u32, expected_name: &str) -> Result<(), String> {
    let current = name_of(pid).ok_or_else(|| crate::tr!("{expected_name} (PID {pid}) 은(는) 이미 종료되었습니다.", "{expected_name} (PID {pid}) has already exited."))?;
    // proc_name 은 이름을 짧게 자를 수 있어 앞부분이 같으면 같은 프로세스로 본다.
    if !(expected_name.starts_with(&current) || current.starts_with(expected_name)) {
        return Err(crate::tr!("PID {pid} 가 이제 다른 프로세스({current})라서 종료하지 않았습니다.", "PID {pid} now belongs to another process ({current}); not terminated."));
    }
    // SAFETY: 단순 시스템 호출.
    if unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) } == 0 {
        Ok(())
    } else {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::EPERM) {
            Err(crate::tr!("{expected_name} 은(는) 다른 사용자/시스템 프로세스라 권한이 없습니다.", "{expected_name} belongs to another user or the system; permission denied."))
        } else {
            Err(format!("{expected_name}: {err}"))
        }
    }
}
