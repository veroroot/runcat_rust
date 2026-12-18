//! 루트 볼륨 사용량 (statfs).

use crate::state::DiskStats;

pub fn read() -> DiskStats {
    unsafe {
        let mut st: libc::statfs = std::mem::zeroed();
        if libc::statfs(c"/".as_ptr(), &mut st) != 0 {
            return DiskStats::default();
        }
        let bsize = st.f_bsize as u64;
        let total_b = st.f_blocks as u64 * bsize;
        let free_b = st.f_bavail as u64 * bsize;
        let total_gb = total_b as f64 / 1e9;
        let used_gb = total_b.saturating_sub(free_b) as f64 / 1e9;
        let pct = if total_gb > 0.0 { (used_gb / total_gb * 100.0).min(100.0) } else { 0.0 };
        DiskStats { used_gb, total_gb, pct }
    }
}
