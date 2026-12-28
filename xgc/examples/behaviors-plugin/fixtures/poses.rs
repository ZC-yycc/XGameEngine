//! 独立于插件实现的姿态基准，供固定步回放和真实播放器使用。

pub const FRAMES: [u32; 7] = [1, 30, 60, 90, 120, 150, 300];

pub fn expected(step: u32) -> ([f32; 4], [f32; 3]) {
    // 从步号直接求闭式解，避免重复宿主逐步累加和欧拉角分解造成的误差。
    // 默认行为约定为每秒绕 Y 轴转 75 度，以及以 0.5 Hz 上下浮动 0.6 米。
    let seconds = f64::from(step) / 60.0;
    let half_angle = (75.0 * seconds).to_radians() / 2.0;
    let (sin, cos) = half_angle.sin_cos();
    let height = 2.0 + 0.6 * (std::f64::consts::PI * seconds).sin();
    (
        [0.0, sin as f32, 0.0, cos as f32],
        [0.0, height as f32, 0.0],
    )
}
