//! Apple Silicon 다이 온도 (IOHIDEventSystem, private API).
//!
//! HID 서비스 전체(키보드·트랙패드 등 포함)를 매번 훑지 않도록,
//! 온도 센서(tdie/tdev) 목록을 한 번 찾아 캐시하고 10분마다 다시 찾는다.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use crate::ffi::*;
use crate::state::Thermal;

const HIDEVT_TEMPERATURE: i64 = 15;
const HIDEVT_TEMP_FIELD: i32 = 15 << 16;
const RESCAN_INTERVAL: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// tdev: CPU 다이 클러스터
    Cpu,
    /// tdie: GPU 다이 (원본 주석: macmon 과 대조 확인)
    Gpu,
}

pub struct ThermalReader {
    client: *mut c_void,
    product_key: CfOwned,
    /// 센서 포인터들을 살려 두는 서비스 배열
    services: Option<CfOwned>,
    sensors: Vec<(CFTypeRef, Kind)>,
    scanned_at: Option<Instant>,
}

// 수집 스레드에서만 사용된다.
unsafe impl Send for ThermalReader {}

impl ThermalReader {
    pub fn new() -> Self {
        let client = unsafe { IOHIDEventSystemClientCreate(std::ptr::null()) };
        Self { client, product_key: cfstr("Product"), services: None, sensors: Vec::new(), scanned_at: None }
    }

    fn rescan(&mut self) {
        self.sensors.clear();
        self.services = None;
        self.scanned_at = Some(Instant::now());
        unsafe {
            let Some(services) = CfOwned::new(IOHIDEventSystemClientCopyServices(self.client)) else { return };
            for i in 0..CFArrayGetCount(services.as_ptr()) {
                let svc = CFArrayGetValueAtIndex(services.as_ptr(), i);
                if svc.is_null() {
                    continue;
                }
                let Some(name_ref) = CfOwned::new(IOHIDServiceClientCopyProperty(svc, self.product_key.as_ptr()))
                else {
                    continue;
                };
                let Some(name) = cf_string(name_ref.as_ptr()) else { continue };
                if name.contains("tdie") {
                    self.sensors.push((svc, Kind::Gpu));
                } else if name.contains("tdev") {
                    self.sensors.push((svc, Kind::Cpu));
                }
            }
            self.services = Some(services);
        }
    }

    unsafe fn temp_of(svc: CFTypeRef) -> Option<f64> {
        let evt = CfOwned::new(IOHIDServiceClientCopyEvent(svc, HIDEVT_TEMPERATURE, 0, 0))?;
        let v = IOHIDEventGetFloatValue(evt.as_ptr(), HIDEVT_TEMP_FIELD);
        (v > 0.0 && v < 150.0).then_some(v)
    }

    pub fn read(&mut self) -> Thermal {
        if self.client.is_null() {
            return Thermal::default();
        }
        if self.scanned_at.map_or(true, |t| t.elapsed() >= RESCAN_INTERVAL) {
            self.rescan();
        }
        let (mut cpu, mut gpu, mut any) = (0.0_f64, 0.0_f64, false);
        for &(svc, kind) in &self.sensors {
            // SAFETY: svc 는 self.services 배열이 살려 두고 있다.
            if let Some(t) = unsafe { Self::temp_of(svc) } {
                any = true;
                match kind {
                    Kind::Cpu => cpu = cpu.max(t),
                    Kind::Gpu => gpu = gpu.max(t),
                }
            }
        }
        if !any && !self.sensors.is_empty() {
            // 센서가 모두 응답하지 않으면 다음 회차에 다시 찾는다 (절전 복귀 등).
            self.scanned_at = None;
        }
        Thermal { cpu_temp: cpu, gpu_temp: gpu }
    }
}
