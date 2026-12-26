//! 验收进程直接读自己的工作集，避免给每次查询引入一个外部解释器及其生命周期。
#[repr(C)]
pub struct Counters {
    size: u32,
    page_fault_count: u32,
    pub peak_working_set: usize,
    pub working_set: usize,
    peak_paged_pool: usize,
    paged_pool: usize,
    peak_non_paged_pool: usize,
    non_paged_pool: usize,
    pagefile_usage: usize,
    pub peak_pagefile_usage: usize,
}

pub fn read() -> Counters {
    #[link(name = "kernel32")]
    extern "system" {
        #[link_name = "GetCurrentProcess"]
        fn get_current_process() -> *mut std::ffi::c_void;
    }
    #[link(name = "psapi")]
    extern "system" {
        #[link_name = "GetProcessMemoryInfo"]
        fn get_process_memory_info(
            process: *mut std::ffi::c_void,
            counters: *mut Counters,
            size: u32,
        ) -> i32;
    }
    // SAFETY: 结构与 PROCESS_MEMORY_COUNTERS 同布局；伪句柄指向本进程，无需关闭。
    let mut counters: Counters = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<Counters>() as u32;
    counters.size = size;
    let result = unsafe { get_process_memory_info(get_current_process(), &mut counters, size) };
    assert_ne!(
        result,
        0,
        "GetProcessMemoryInfo: {}",
        std::io::Error::last_os_error()
    );
    counters
}
