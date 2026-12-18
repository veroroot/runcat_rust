//! 지표 수집기. macOS 전용 (IOKit · SMC · libc) 과 공용 (sysinfo · Ollama HTTP) 으로 나뉜다.
//! Windows 수집은 `win::collector` 에서 한다.

#[cfg(target_os = "macos")]
pub mod battery;
#[cfg(target_os = "macos")]
pub mod disk;
#[cfg(target_os = "macos")]
pub mod gpu;
#[cfg(target_os = "macos")]
pub mod network;
pub mod ollama;
pub mod process;
#[cfg(target_os = "macos")]
pub mod smc;
#[cfg(target_os = "macos")]
pub mod thermal;
