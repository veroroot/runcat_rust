//! 배터리 상태 (IOPowerSources) 및 충전기 와트 (IOPSCopyExternalPowerAdapterDetails).

use std::time::{Duration, Instant};

use crate::ffi::*;
use crate::state::BatteryView;

const CHARGER_REFRESH: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug)]
pub struct RawBattery {
    pub pct: f64,
    pub plugged: bool,
    /// None = 계산 중 / 무제한
    pub secs_left: Option<i64>,
}

/// 내장 배터리 정보. 데스크톱 Mac 은 None.
pub fn read() -> Option<RawBattery> {
    unsafe {
        let blob = CfOwned::new(IOPSCopyPowerSourcesInfo())?;
        let list = CfOwned::new(IOPSCopyPowerSourcesList(blob.as_ptr()))?;
        for i in 0..CFArrayGetCount(list.as_ptr()) {
            let ps = CFArrayGetValueAtIndex(list.as_ptr(), i);
            let desc = IOPSGetPowerSourceDescription(blob.as_ptr(), ps);
            if desc.is_null() {
                continue;
            }
            if cf_string(dict_get(desc, "Type")).as_deref() != Some("InternalBattery") {
                continue;
            }
            if cf_bool(dict_get(desc, "Is Present")) == Some(false) {
                continue;
            }
            let cur = cf_f64(dict_get(desc, "Current Capacity"))?;
            let max = cf_f64(dict_get(desc, "Max Capacity")).filter(|m| *m > 0.0).unwrap_or(100.0);
            let plugged = cf_string(dict_get(desc, "Power Source State")).as_deref() == Some("AC Power");
            let tte = cf_i64(dict_get(desc, "Time to Empty")).unwrap_or(-1);
            let secs_left = if plugged || tte < 0 { None } else { Some(tte * 60) };
            return Some(RawBattery { pct: (cur / max * 100.0).clamp(0.0, 100.0), plugged, secs_left });
        }
        None
    }
}

fn charger_watts() -> i64 {
    unsafe {
        match CfOwned::new(IOPSCopyExternalPowerAdapterDetails()) {
            Some(d) => cf_i64(dict_get(d.as_ptr(), "Watts")).unwrap_or(0),
            None => 0,
        }
    }
}

/// 충전기 와트는 전원 연결 상태가 바뀌거나 15초가 지났을 때만 재조회한다.
#[derive(Default)]
pub struct ChargerCache {
    last: Option<(bool, i64, Instant)>,
}

impl ChargerCache {
    pub fn view(&mut self) -> Option<BatteryView> {
        let b = read()?;
        let now = Instant::now();
        let watts = if !b.plugged {
            self.last = Some((false, 0, now));
            0
        } else {
            match self.last {
                Some((true, w, at)) if w != 0 && now.duration_since(at) < CHARGER_REFRESH => w,
                _ => {
                    let w = charger_watts();
                    self.last = Some((true, w, now));
                    w
                }
            }
        };
        let remain = if b.plugged {
            if watts > 0 {
                (if crate::i18n::ko() { format!("충전 중: {watts}W") } else { format!("Charging: {watts}W") })
            } else {
                crate::i18n::t("충전 중", "Charging").to_string()
            }
        } else {
            match b.secs_left {
                Some(secs) => {
                    let mins = secs / 60;
                    (if crate::i18n::ko() { format!("{}시간 {}분 남음", mins / 60, mins % 60) } else { format!("{}h {}m left", mins / 60, mins % 60) })
                }
                None => "--".to_string(),
            }
        };
        Some(BatteryView { pct: b.pct, plugged: b.plugged, remain })
    }
}
