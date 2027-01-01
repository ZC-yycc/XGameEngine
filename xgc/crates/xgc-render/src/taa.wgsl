//! 时间抗锯齿的历史解析：当前帧颜色 + 深度反投影到上一帧 + 邻域钳制的历史混合。
//!
//! 上一帧未抖动的视图投影将本帧抖动采样点还原到稳定像素中心。透视天空只重投影
//! 方向，几何仍使用实际深度。历史先被当前帧 3×3 邻域钳制再混合，抑制拖影。`blend = 0` 即直通
//! 当前帧（首帧、重投影越界、相机背后），保证默认关 / 重置后的第一帧与不开 TAA 逐位
//! 一致。

struct TaaParams {
    inv_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    jitter_uv: vec2<f32>,
    depth_jitter_uv: vec2<f32>,
    blend: f32,
    clamp_scale: f32,
    resolution: vec2<f32>,
    sky_inverse: mat4x4<f32>,
};

@group(0) @binding(0) var current_tex: texture_2d<f32>;
@group(0) @binding(1) var depth_tex: texture_depth_2d;
@group(0) @binding(2) var history_tex: texture_2d<f32>;
@group(0) @binding(3) var linear_sampler: sampler;
@group(0) @binding(4) var<uniform> params: TaaParams;
@group(0) @binding(5) var motion_tex: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(index & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = clip.xy / params.resolution;
    let pixel = vec2<i32>(clip.xy);
    let max_pixel = vec2<i32>(params.resolution) - vec2<i32>(1, 1);
    let d = textureLoad(depth_tex, clamp(pixel, vec2<i32>(0, 0), max_pixel), 0);
    // 显示阶段只取 RGB。历史 A 的绝对值保留本帧未混合深度的补数。
    let rgb = textureSampleLevel(current_tex, linear_sampler, uv, 0.0).rgb;
    if params.blend <= 0.0 {
        return vec4<f32>(rgb, 1.0 - d);
    }
    // 没有刚体运动时仅绑定一张清零的 1×1 占位。多重采样取与深度相同的第 0 个样本。
    var motion = vec4<f32>(0.0);
    if all(textureDimensions(motion_tex) == vec2<u32>(params.resolution)) {
        motion = textureLoad(motion_tex, pixel, 0);
    }
    // 负号表示该样本来自移动刚体。移动数据在下一帧已改写，标志必须随历史颜色保存。
    let current = vec4<f32>(rgb, select(1.0 - d, d - 1.0, motion.w != 0.0));
    var projected: vec2<f32>;
    var expected: f32;
    if motion.w < 0.0 {
        return current;
    } else if motion.w > 0.0 {
        projected = uv + motion.xy - params.jitter_uv;
        expected = motion.z;
    } else {
        let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
        // 深度清屏值才代表背景，接近远裁面的几何仍是有限点。
        // 反投影已经以当前相机为原点。齐次方向 w=0 使上帧平移和原点差不进入天空采样。
        let sky = d == 1.0 && params.inv_view_proj[2].w != 0.0;
        var world: vec4<f32>;
        if sky {
            let ray = params.sky_inverse * vec4<f32>(ndc, 1.0, 1.0);
            world = vec4<f32>(ray.xyz, 0.0);
        } else {
            let h = params.inv_view_proj * vec4<f32>(ndc, d, 1.0);
            if abs(h.w) < 1.0e-6 {
                return current;
            }
            world = vec4<f32>(h.xyz / h.w, 1.0);
        }
        let previous = params.prev_view_proj * world;
        if previous.w <= 1.0e-6 {
            return current;
        }
        let previous_ndc = previous.xy / previous.w;
        // 当前深度在 uv 处采样，对应无抖动坐标 uv - jitter_uv。
        // 历史取 uv + (上一帧无抖动投影 - 本帧无抖动投影)。静止镜头下偏移应抵消。
        projected = vec2<f32>(
            previous_ndc.x * 0.5 + 0.5,
            0.5 - previous_ndc.y * 0.5,
        );
        expected = select(1.0 - previous.z / previous.w, 0.0, sky);
    }
    let previous_uv = projected + params.jitter_uv;
    if previous_uv.x < 0.0 || previous_uv.x > 1.0 || previous_uv.y < 0.0 || previous_uv.y > 1.0 {
        return current;
    }
    // 深度仍在上帧抖动后的采样点。直接取四点，避免双线性插值伪造遮挡体之间的深度。
    let depth_uv = projected + params.depth_jitter_uv;
    let recorded = textureGather(3, history_tex, linear_sampler, depth_uv);
    let tolerance = max(1.0e-6, 0.02 * expected);
    // 四点中只要有前一帧更近的移动遮挡体，历史颜色就可能仍含它的贡献。
    // 静止轮廓仍使用整个深度区间，保留抖动积累的子像素覆盖。
    if any(recorded < vec4<f32>(-expected - tolerance)) {
        return current;
    }
    let depths = abs(recorded);
    if all(depths > vec4<f32>(expected + tolerance)) || all(depths < vec4<f32>(expected - tolerance)) {
        return current;
    }
    var lo = rgb;
    var hi = rgb;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let coord = clamp(pixel + vec2<i32>(x, y), vec2<i32>(0, 0), max_pixel);
            let neighbour = textureLoad(current_tex, coord, 0).rgb;
            lo = min(lo, neighbour);
            hi = max(hi, neighbour);
        }
    }
    let spread = (hi - lo) * params.clamp_scale;
    var history = textureSampleLevel(history_tex, linear_sampler, previous_uv, 0.0).rgb;
    history = clamp(history, lo - spread, hi + spread);
    return vec4<f32>(mix(rgb, history, params.blend), current.a);
}
