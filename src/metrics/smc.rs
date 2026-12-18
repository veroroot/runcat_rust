//! SMC(AppleSMC) 팬 RPM 조회. 연결은 유지하고 실패 시 1회 재연결한다.

use std::ffi::c_void;
use std::mem::size_of;

use crate::ffi::*;
use crate::state::Fan;

#[repr(C)]
#[derive(Clone, Copy, Default)]
#[allow(dead_code)] // C 레이아웃을 맞추기 위한 필드 (커널이 읽고 씀)
struct SmcVers {
    major: u8,
    minor: u8,
    build: u8,
    reserved: u8,
    release: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
#[allow(dead_code)] // C 레이아웃을 맞추기 위한 필드 (커널이 읽고 씀)
struct SmcPLimit {
    version: u16,
    length: u16,
    cpu_p_limit: u32,
    gpu_p_limit: u32,
    mem_p_limit: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
#[allow(dead_code)] // C 레이아웃을 맞추기 위한 필드 (커널이 읽고 씀)
struct SmcKeyInfo {
    data_size: u32,
    data_type: u32,
    data_attributes: u8,
}

/// C 의 SMCParamStruct 와 동일한 자연 정렬 레이아웃 (80 바이트).
#[repr(C)]
#[derive(Clone, Copy, Default)]
#[allow(dead_code)] // C 레이아웃을 맞추기 위한 필드 (커널이 읽고 씀)
struct SmcParam {
    key: u32,
    vers: SmcVers,
    p_limit: SmcPLimit,
    key_info: SmcKeyInfo,
    result: u8,
    status: u8,
    data8: u8,
    data32: u32,
    bytes: [u8; 32],
}

const _: () = assert!(size_of::<SmcParam>() == 80);

const K_SMC_HANDLE_YPC_EVENT: u32 = 2;
const K_SMC_READ_KEY: u8 = 5;
const K_SMC_GET_KEY_INFO: u8 = 9;

fn key_code(s: &str) -> u32 {
    let b = s.as_bytes();
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// 커널 호출 실패(연결 문제)와 SMC 가 키를 모르는 경우를 구분한다.
enum ReadErr {
    Kernel,
    NoKey,
}

pub struct Smc {
    conn: Option<io_connect_t>,
}

impl Smc {
    pub fn new() -> Self {
        Self { conn: None }
    }

    fn open() -> Option<io_connect_t> {
        unsafe {
            let svc = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching(c"AppleSMC".as_ptr()));
            if svc == 0 {
                return None;
            }
            let mut conn: io_connect_t = 0;
            let ret = IOServiceOpen(svc, mach_task_self_, 0, &mut conn);
            IOObjectRelease(svc);
            (ret == 0).then_some(conn)
        }
    }

    fn get_conn(&mut self) -> Option<io_connect_t> {
        if self.conn.is_none() {
            self.conn = Self::open();
        }
        self.conn
    }

    pub fn close(&mut self) {
        if let Some(c) = self.conn.take() {
            unsafe {
                IOServiceClose(c);
            }
        }
    }

    fn call(conn: io_connect_t, input: &SmcParam) -> Result<SmcParam, ReadErr> {
        let mut out = SmcParam::default();
        let mut out_size = size_of::<SmcParam>();
        let ret = unsafe {
            IOConnectCallStructMethod(
                conn,
                K_SMC_HANDLE_YPC_EVENT,
                input as *const SmcParam as *const c_void,
                size_of::<SmcParam>(),
                &mut out as *mut SmcParam as *mut c_void,
                &mut out_size,
            )
        };
        if ret != 0 {
            return Err(ReadErr::Kernel);
        }
        if out.result != 0 {
            return Err(ReadErr::NoKey);
        }
        Ok(out)
    }

    /// (값 바이트, 데이터 타입 4글자 코드)
    fn read_key(conn: io_connect_t, key: &str) -> Result<(Vec<u8>, u32), ReadErr> {
        let info_req = SmcParam { key: key_code(key), data8: K_SMC_GET_KEY_INFO, ..Default::default() };
        let info = Self::call(conn, &info_req)?;
        let size = info.key_info.data_size.min(32);
        let read_req = SmcParam {
            key: key_code(key),
            key_info: SmcKeyInfo { data_size: size, ..Default::default() },
            data8: K_SMC_READ_KEY,
            ..Default::default()
        };
        let out = Self::call(conn, &read_req)?;
        Ok((out.bytes[..size as usize].to_vec(), info.key_info.data_type))
    }

    /// 팬 RPM 값 해석.
    /// - Apple Silicon: "flt " little-endian IEEE754 float
    /// - Intel: "fpe2" big-endian 16비트 고정소수점 (하위 2비트가 소수부)
    fn as_rpm((raw, ty): (Vec<u8>, u32)) -> Option<f64> {
        if ty == key_code("fpe2") && raw.len() >= 2 {
            return Some(u16::from_be_bytes([raw[0], raw[1]]) as f64 / 4.0);
        }
        (raw.len() >= 4).then(|| f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as f64)
    }

    /// 팬 목록. 팬 없는 기기(MacBook Air 등)는 빈 Vec.
    pub fn fans(&mut self) -> Vec<Fan> {
        let Some(mut conn) = self.get_conn() else { return Vec::new() };
        let num = match Self::read_key(conn, "FNum") {
            Ok((v, _)) => v,
            Err(ReadErr::NoKey) => return Vec::new(),
            Err(ReadErr::Kernel) => {
                // 연결이 끊긴 경우 1회 재연결
                self.close();
                let Some(c) = self.get_conn() else { return Vec::new() };
                conn = c;
                match Self::read_key(conn, "FNum") {
                    Ok((v, _)) => v,
                    Err(_) => return Vec::new(),
                }
            }
        };
        let n = num.first().copied().unwrap_or(0);
        (0..n)
            .map(|i| {
                let rpm = Self::read_key(conn, &format!("F{i}Ac")).ok().and_then(Self::as_rpm).unwrap_or(0.0);
                let max_rpm = Self::read_key(conn, &format!("F{i}Mx"))
                    .ok()
                    .and_then(Self::as_rpm)
                    .filter(|m| *m > 0.0)
                    .unwrap_or(6000.0);
                Fan { rpm, max_rpm }
            })
            .collect()
    }
}

impl Drop for Smc {
    fn drop(&mut self) {
        self.close();
    }
}
