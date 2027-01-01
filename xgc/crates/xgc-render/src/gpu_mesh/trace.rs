//! 仅在角色离屏专项明确打开诊断时按帧累加。每次写缓冲独立计时。
use std::cell::Cell;
use std::time::Instant;

#[derive(Default, Copy, Clone, serde::Serialize)]
pub(crate) struct Trace {
    #[cfg(windows)]
    clock: [[u64; 3]; 9],
    pub inputs_ns: u64,
    pub count: u32,
    pub vertices: usize,
    pub evaluate: u64,
    pub normalize: u64,
    pub encode_position: u64,
    pub write_position: u64,
    pub encode_normal: u64,
    pub write_normal: u64,
}

thread_local! {
    static CURRENT: Cell<Option<Trace>> = const { Cell::new(None) };
}

pub(crate) fn begin() {
    CURRENT.set(Some(Trace::default()));
    phase(0);
}

// 依次为帧首、更新、列表、阴影开始、拟合输入、包围合并、阴影提交、绘制返回、设备完成。
pub(crate) fn phase(index: usize) {
    #[cfg(windows)]
    if let Some(mut data) = CURRENT.get() {
        data.clock[index] = crate::thread_time::sample();
        CURRENT.set(Some(data));
    }
    #[cfg(not(windows))]
    let _ = index;
}

pub(crate) fn finish() -> Trace {
    CURRENT.take().unwrap()
}

pub(crate) struct Timer(Option<Instant>);
impl Timer {
    pub fn start() -> Self {
        Self(CURRENT.get().map(|_| Instant::now()))
    }
    pub fn mark(&mut self, store: impl FnOnce(&mut Trace, u64)) {
        if let Some(start) = self.0 {
            let now = Instant::now();
            let mut data = CURRENT.get().unwrap();
            store(&mut data, (now - start).as_nanos() as u64);
            CURRENT.set(Some(data));
            self.0 = Some(now);
        }
    }
}
