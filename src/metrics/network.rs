//! 네트워크 송수신 속도 (getifaddrs 의 AF_LINK if_data 카운터).
//!
//! if_data 의 바이트 카운터는 32비트라 4GB 마다 되감기지만,
//! 인터페이스별로 wrapping_sub 로 델타를 구하므로 1초 주기에서는 문제가 없다.

use std::collections::HashMap;
use std::ffi::CStr;
use std::time::{Instant, SystemTime};

use crate::state::NetStats;

const AF_INET: u8 = 2;
const AF_LINK: u8 = 18;
const IFF_UP: u32 = 0x1;
const IFF_LOOPBACK: u32 = 0x8;
const IFF_RUNNING: u32 = 0x40;

/// <net/if_var.h> struct if_data 의 앞부분 (바이트 카운터까지).
#[repr(C)]
struct IfDataPrefix {
    _bytes: [u8; 8], // ifi_type .. ifi_unused1
    _mtu: u32,
    _metric: u32,
    _baudrate: u32,
    _ipackets: u32,
    _ierrors: u32,
    _opackets: u32,
    _oerrors: u32,
    _collisions: u32,
    ibytes: u32,
    obytes: u32,
}

#[derive(Default)]
pub struct NetMeter {
    prev: HashMap<String, (u32, u32)>,
    /// (단조 시각, 벽시계 시각)
    prev_time: Option<(Instant, SystemTime)>,
}

/// 벽시계가 단조 시계보다 이만큼 더 흘렀으면 그 사이 잠자기가 있었던 것
const SLEEP_GAP_SECS: f64 = 5.0;

struct Snapshot {
    counters: HashMap<String, (u32, u32)>,
    /// IPv4 주소가 있고 UP/RUNNING 인 인터페이스 (루프백 제외)
    active: Vec<String>,
}

fn snapshot() -> Option<Snapshot> {
    let mut counters = HashMap::new();
    let mut active = Vec::new();
    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) != 0 {
            return None;
        }
        let mut p = ifap;
        while !p.is_null() {
            let ifa = &*p;
            p = ifa.ifa_next;
            if ifa.ifa_addr.is_null() || ifa.ifa_name.is_null() {
                continue;
            }
            let flags = ifa.ifa_flags as u32;
            if flags & IFF_LOOPBACK != 0 {
                continue;
            }
            let name = CStr::from_ptr(ifa.ifa_name).to_string_lossy().into_owned();
            let family = (*ifa.ifa_addr).sa_family;
            if family == AF_LINK && !ifa.ifa_data.is_null() {
                let d = &*(ifa.ifa_data as *const IfDataPrefix);
                counters.insert(name, (d.obytes, d.ibytes));
            } else if family == AF_INET && flags & IFF_UP != 0 && flags & IFF_RUNNING != 0 && !active.contains(&name)
            {
                active.push(name);
            }
        }
        libc::freeifaddrs(ifap);
    }
    Some(Snapshot { counters, active })
}

impl NetMeter {
    /// 메뉴를 다시 열 때 오래된 기준값을 버린다.
    pub fn reset(&mut self) {
        self.prev.clear();
        self.prev_time = None;
    }

    pub fn sample(&mut self) -> NetStats {
        let Some(snap) = snapshot() else { return NetStats::default() };
        let now = (Instant::now(), SystemTime::now());
        let iface = snap
            .active
            .iter()
            .find(|n| n.starts_with("en"))
            .or_else(|| snap.active.first())
            .cloned()
            .unwrap_or_default();

        let mut stats = NetStats { iface, ..Default::default() };
        if let Some((mono0, wall0)) = self.prev_time {
            let dt = now.0.duration_since(mono0).as_secs_f64();
            let wall_dt = now.1.duration_since(wall0).map_or(0.0, |d| d.as_secs_f64());
            // Instant 는 잠자기 동안 멈추지만 Power Nap 등으로 그 사이에도 트래픽이 쌓인다.
            // 그대로 나누면 깨어난 직후 수백 MB/s 가 찍히므로, 잠자기를 걸친 구간은 버린다.
            let slept = wall_dt - dt > SLEEP_GAP_SECS;
            if dt > 0.0 && !slept {
                let (mut up, mut down) = (0u64, 0u64);
                for (name, &(o, i)) in &snap.counters {
                    if let Some(&(po, pi)) = self.prev.get(name) {
                        up += o.wrapping_sub(po) as u64;
                        down += i.wrapping_sub(pi) as u64;
                    }
                }
                stats.up_kb = up as f64 / dt / 1024.0;
                stats.down_kb = down as f64 / dt / 1024.0;
            }
        }
        self.prev = snap.counters;
        self.prev_time = Some(now);
        stats
    }
}
