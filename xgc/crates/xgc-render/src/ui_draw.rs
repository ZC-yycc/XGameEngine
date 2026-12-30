/// cover 模式的 UV 裁剪：返回 `[offset_x, offset_y, scale_x, scale_y]`。
pub fn cover_uv(source: [f32; 2], target: [f32; 2]) -> [f32; 4] {
    if source[0] <= 0.0 || source[1] <= 0.0 || target[0] <= 0.0 || target[1] <= 0.0 {
        return [0.0, 0.0, 1.0, 1.0];
    }
    let source_aspect = source[0] / source[1];
    let target_aspect = target[0] / target[1];
    if source_aspect > target_aspect {
        let scale = target_aspect / source_aspect;
        [(1.0 - scale) * 0.5, 0.0, scale, 1.0]
    } else {
        let scale = source_aspect / target_aspect;
        [0.0, (1.0 - scale) * 0.5, 1.0, scale]
    }
}
