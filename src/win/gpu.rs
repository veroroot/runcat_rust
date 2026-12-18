//! GPU 사용률: 성능 카운터 "\GPU Engine(*)\Utilization Percentage" (작업 관리자와 같은 방식).
//!
//! 인스턴스 이름은 "pid_1234_luid_0x…_phys_0_eng_3_engtype_3D" 처럼 프로세스 · 엔진별로 나뉜다.
//! 엔진(luid … engtype)별로 모든 프로세스 값을 더하고, 가장 바쁜 엔진의 값을 GPU 사용률로 본다.
//! 그래픽 카드 제조사와 관계없이 동작한다. 카운터가 없으면(가상 머신 등) 0 을 돌려준다.

use std::collections::HashMap;
use std::ptr::{null, null_mut};

use windows_sys::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
};

use super::sys::wide;

/// PDH_CSTATUS_VALID_DATA / PDH_CSTATUS_NEW_DATA
const STATUS_OK: [u32; 2] = [0, 1];

pub struct GpuReader {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    /// PDH 버퍼 (f64 정렬을 위해 u64 로 잡는다)
    buf: Vec<u64>,
}

impl GpuReader {
    pub fn new() -> Option<Self> {
        let path = wide("\\GPU Engine(*)\\Utilization Percentage");
        // SAFETY: 출력 포인터는 지역 변수, 실패하면 열었던 쿼리를 닫는다.
        unsafe {
            let mut query: PDH_HQUERY = null_mut();
            if PdhOpenQueryW(null(), 0, &mut query) != 0 {
                return None;
            }
            let mut counter: PDH_HCOUNTER = null_mut();
            if PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) != 0 {
                PdhCloseQuery(query);
                return None;
            }
            // 사용률은 두 번 잰 차이로 계산되므로 첫 값을 미리 모아 둔다.
            PdhCollectQueryData(query);
            Some(Self { query, counter, buf: Vec::new() })
        }
    }

    /// 0 ~ 100 (%)
    pub fn read(&mut self) -> f64 {
        // SAFETY: 버퍼 크기는 PDH 가 알려 준 만큼 잡고, 돌려준 개수만큼만 읽는다.
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return 0.0;
            }
            let (mut size, mut count) = (0u32, 0u32);
            let rc = PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, null_mut());
            if rc != PDH_MORE_DATA || size == 0 {
                return 0.0;
            }
            self.buf.clear();
            self.buf.resize((size as usize).div_ceil(8), 0);
            let items = self.buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, items) != 0 {
                return 0.0;
            }
            let mut engines: HashMap<String, f64> = HashMap::new();
            for item in std::slice::from_raw_parts(items, count as usize) {
                if !STATUS_OK.contains(&item.FmtValue.CStatus) || item.szName.is_null() {
                    continue;
                }
                let name = wide_to_string(item.szName);
                // "pid_…_" 앞부분을 떼어 같은 엔진끼리 더한다.
                let key = name.find("luid_").map_or(name.as_str(), |i| &name[i..]).to_string();
                *engines.entry(key).or_default() += item.FmtValue.Anonymous.doubleValue;
            }
            engines.values().copied().fold(0.0, f64::max).clamp(0.0, 100.0)
        }
    }
}

impl Drop for GpuReader {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

/// 널로 끝나는 UTF-16 → String
unsafe fn wide_to_string(p: *const u16) -> String {
    let mut len = 0;
    // SAFETY: 호출하는 쪽이 널로 끝나는 문자열을 넘긴다.
    unsafe {
        while *p.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
    }
}
