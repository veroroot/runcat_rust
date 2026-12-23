//! 잠자기 방지 (`caffeinate -i` 와 같은 IOKit 전원 단언).
//!
//! 사용자가 자리를 비워도 시스템이 잠들지 않게 한다. 화면은 평소대로 꺼진다.
//! 배터리 사용 중에 노트북 덮개를 닫으면 macOS 가 그래도 잠재운다.
//! TrayPaws 가 종료되면(비정상 종료 포함) OS 가 단언을 자동으로 풀어 준다.

use crate::ffi::{cfstr, CFTypeRef};

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOPMAssertionCreateWithName(
        assertion_type: CFTypeRef,
        level: u32,
        name: CFTypeRef,
        assertion_id: *mut u32,
    ) -> i32;
    fn IOPMAssertionRelease(assertion_id: u32) -> i32;
}

const K_IOPM_ASSERTION_LEVEL_ON: u32 = 255;

/// 잡고 있는 전원 단언. Drop 시 해제.
pub struct SleepGuard(u32);

impl SleepGuard {
    pub fn acquire() -> Option<Self> {
        let kind = cfstr("PreventUserIdleSystemSleep");
        let name = cfstr("TrayPaws: prevent sleep");
        let mut id = 0u32;
        // SAFETY: CFString 두 개는 호출 동안 살아 있고, id 는 유효한 출력 포인터.
        let rc = unsafe {
            IOPMAssertionCreateWithName(kind.as_ptr(), K_IOPM_ASSERTION_LEVEL_ON, name.as_ptr(), &mut id)
        };
        (rc == 0).then_some(Self(id))
    }
}

impl Drop for SleepGuard {
    fn drop(&mut self) {
        unsafe {
            IOPMAssertionRelease(self.0);
        }
    }
}
