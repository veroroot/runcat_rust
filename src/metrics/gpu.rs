//! Apple Silicon GPU 사용률 (IOKit AGXAccelerator → PerformanceStatistics).

use crate::ffi::*;
use crate::state::GpuStats;

pub struct GpuReader {
    key: CfOwned,
}

impl GpuReader {
    pub fn new() -> Self {
        Self { key: cfstr("PerformanceStatistics") }
    }

    pub fn read(&self) -> GpuStats {
        let mut stats = GpuStats::default();
        unsafe {
            let matching = IOServiceMatching(c"AGXAccelerator".as_ptr());
            if matching.is_null() {
                return stats;
            }
            let mut iter: io_iterator_t = 0;
            if IOServiceGetMatchingServices(kIOMainPortDefault, matching, &mut iter) != 0 {
                return stats;
            }
            let service = IOIteratorNext(iter);
            if service != 0 {
                let prop = IORegistryEntryCreateCFProperty(service, self.key.as_ptr(), std::ptr::null(), 0);
                if let Some(dict) = CfOwned::new(prop) {
                    let d = dict.as_ptr();
                    stats.device = cf_i64(dict_get(d, "Device Utilization %")).unwrap_or(0);
                    stats.renderer = cf_i64(dict_get(d, "Renderer Utilization %")).unwrap_or(0);
                    stats.tiler = cf_i64(dict_get(d, "Tiler Utilization %")).unwrap_or(0);
                }
                IOObjectRelease(service);
            }
            IOObjectRelease(iter);
        }
        stats
    }
}
