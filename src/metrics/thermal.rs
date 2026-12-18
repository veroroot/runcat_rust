//! Apple Silicon 다이 온도 (IOHIDEventSystem, private API).

use std::ffi::c_void;

use crate::ffi::*;
use crate::state::Thermal;

const HIDEVT_TEMPERATURE: i64 = 15;
const HIDEVT_TEMP_FIELD: i32 = (15 << 16) | 0;

pub struct ThermalReader {
    client: *mut c_void,
    product_key: CfOwned,
}

// 클라이언트는 수집 스레드에서만 사용된다.
unsafe impl Send for ThermalReader {}

impl ThermalReader {
    pub fn new() -> Self {
        let client = unsafe { IOHIDEventSystemClientCreate(std::ptr::null()) };
        Self { client, product_key: cfstr("Product") }
    }

    unsafe fn temp_of(svc: CFTypeRef) -> Option<f64> {
        let evt = CfOwned::new(IOHIDServiceClientCopyEvent(svc, HIDEVT_TEMPERATURE, 0, 0))?;
        let v = IOHIDEventGetFloatValue(evt.as_ptr(), HIDEVT_TEMP_FIELD);
        (v > 0.0 && v < 150.0).then_some(v)
    }

    pub fn read(&self) -> Thermal {
        if self.client.is_null() {
            return Thermal::default();
        }
        let mut tdie: Vec<f64> = Vec::new();
        let mut tdev: Vec<f64> = Vec::new();
        unsafe {
            let Some(services) = CfOwned::new(IOHIDEventSystemClientCopyServices(self.client)) else {
                return Thermal::default();
            };
            let n = CFArrayGetCount(services.as_ptr());
            for i in 0..n {
                let svc = CFArrayGetValueAtIndex(services.as_ptr(), i);
                if svc.is_null() {
                    continue;
                }
                let Some(name_ref) = CfOwned::new(IOHIDServiceClientCopyProperty(svc, self.product_key.as_ptr()))
                else {
                    continue;
                };
                let Some(name) = cf_string(name_ref.as_ptr()) else { continue };
                // 관심 센서만 이벤트를 읽는다 (원본은 모든 센서를 읽었음).
                let bucket = if name.contains("tdie") {
                    &mut tdie
                } else if name.contains("tdev") {
                    &mut tdev
                } else {
                    continue;
                };
                if let Some(t) = Self::temp_of(svc) {
                    bucket.push(t);
                }
            }
        }
        // 원본 주석: tdev = CPU 다이 클러스터, tdie = GPU 다이 (macmon 과 대조 확인)
        let max = |v: &[f64]| v.iter().cloned().fold(0.0_f64, f64::max);
        Thermal { cpu_temp: max(&tdev), gpu_temp: max(&tdie) }
    }
}
