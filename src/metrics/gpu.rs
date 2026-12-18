//! Apple Silicon GPU 사용률 (IOKit AGXAccelerator → PerformanceStatistics).
//!
//! 메뉴가 닫혀 있어도 아이콘 속도 결정을 위해 1~2초마다 읽으므로,
//! IORegistry 검색은 한 번만 하고 서비스 핸들을 재사용한다.

use crate::ffi::*;
use crate::state::GpuStats;

pub struct GpuReader {
    key: CfOwned,
    /// 캐시한 AGXAccelerator 서비스 (0 = 없음)
    service: io_service_t,
}

impl GpuReader {
    pub fn new() -> Self {
        Self { key: cfstr("PerformanceStatistics"), service: 0 }
    }

    fn find_service() -> io_service_t {
        unsafe {
            let matching = IOServiceMatching(c"AGXAccelerator".as_ptr());
            if matching.is_null() {
                return 0;
            }
            let mut iter: io_iterator_t = 0;
            if IOServiceGetMatchingServices(kIOMainPortDefault, matching, &mut iter) != 0 {
                return 0;
            }
            let service = IOIteratorNext(iter);
            IOObjectRelease(iter);
            service
        }
    }

    pub fn read(&mut self) -> GpuStats {
        let mut stats = GpuStats::default();
        if self.service == 0 {
            self.service = Self::find_service();
            if self.service == 0 {
                return stats;
            }
        }
        unsafe {
            let prop = IORegistryEntryCreateCFProperty(self.service, self.key.as_ptr(), std::ptr::null(), 0);
            match CfOwned::new(prop) {
                Some(dict) => {
                    let d = dict.as_ptr();
                    stats.device = cf_i64(dict_get(d, "Device Utilization %")).unwrap_or(0);
                    stats.renderer = cf_i64(dict_get(d, "Renderer Utilization %")).unwrap_or(0);
                    stats.tiler = cf_i64(dict_get(d, "Tiler Utilization %")).unwrap_or(0);
                }
                None => {
                    // 서비스가 사라졌을 수 있다 → 다음에 다시 검색
                    IOObjectRelease(self.service);
                    self.service = 0;
                }
            }
        }
        stats
    }
}

impl Drop for GpuReader {
    fn drop(&mut self) {
        if self.service != 0 {
            unsafe {
                IOObjectRelease(self.service);
            }
        }
    }
}
