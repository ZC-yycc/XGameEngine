//! 工作集含宿主和驱动的进程内内存。设备专用内存另采，不从工作集推算。
#[cfg(windows)]
#[path = "process_memory.rs"]
mod process_memory;

#[cfg(windows)]
pub fn peak_working_set() -> Option<u64> {
    Some(process_memory::read().peak_working_set as u64)
}

#[cfg(target_os = "linux")]
pub fn peak_working_set() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let kib = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))?
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()?;
    Some(kib * 1024)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn peak_working_set() -> Option<u64> {
    None
}
