// 只重绘变换改变的刚体，沿用主通道深度与当帧抖动。上帧裁剪坐标随表面做透视插值。
struct MotionFrame {
    view_proj: mat4x4<f32>,
    inv_size: vec2<f32>,
    jitter_uv: vec2<f32>,
};
@group(0) @binding(0) var<uniform> frame: MotionFrame;

struct Output {
    @builtin(position) pixel: vec4<f32>,
    @location(0) previous: vec4<f32>,
};

@vertex
fn vs(
    @location(0) position: vec3<f32>,
    @location(1) a: vec4<f32>,
    @location(2) b: vec4<f32>,
    @location(3) c: vec4<f32>,
    @location(4) d: vec4<f32>,
    @location(5) pa: vec4<f32>,
    @location(6) pb: vec4<f32>,
    @location(7) pc: vec4<f32>,
    @location(8) pd: vec4<f32>,
) -> Output {
    let world = mat4x4<f32>(a, b, c, d) * vec4<f32>(position, 1.0);
    var out: Output;
    out.pixel = frame.view_proj * world;
    out.previous = mat4x4<f32>(pa, pb, pc, pd) * vec4<f32>(position, 1.0);
    return out;
}

@fragment
fn fs(input: Output) -> @location(0) vec4<f32> {
    let old = input.previous;
    if old.w <= 1e-6 || old.z < 0.0 || old.z > old.w {
        return vec4<f32>(0.0, 0.0, 0.0, -1.0);
    }
    let ndc = old.xyz / old.w;
    let previous_uv = ndc.xy * vec2<f32>(0.5, -0.5) + 0.5;
    let motion = (previous_uv + frame.jitter_uv) - input.pixel.xy * frame.inv_size;
    // 用相对位移避免以半精度保存整屏绝对坐标。A=0 对应未改写的相机重投影。
    return vec4<f32>(motion, 1.0 - ndc.z, 1.0);
}
