//! 仅供 Windows 渲染测试与播放器基准共用，取当前线程的累计周期数、内核和用户时间。
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::{
        Threading::{GetCurrentThread, GetThreadTimes},
        WindowsProgramming::QueryThreadCycleTime,
    },
};

// 线程时间是系统累计的 100 ns 单位，观测粒度可能比一帧更粗。周期数单独报告。
pub(crate) fn sample() -> [u64; 3] {
    let mut cycles = 0;
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: 伪句柄仅在当前线程使用。所有输出都指向独立且可写的本地变量。
    unsafe {
        let handle = GetCurrentThread();
        assert_ne!(QueryThreadCycleTime(handle, &mut cycles), 0);
        assert_ne!(
            GetThreadTimes(handle, &mut start, &mut end, &mut kernel, &mut user),
            0
        );
    }
    let ticks = |v: FILETIME| u64::from(v.dwLowDateTime) | (u64::from(v.dwHighDateTime) << 32);
    [cycles, ticks(kernel), ticks(user)]
}
