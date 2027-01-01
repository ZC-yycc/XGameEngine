// 只重绘运动表面，沿用主通道深度与当帧抖动。上帧裁剪坐标随表面做透视插值。
struct MotionFrame {
    view_proj: mat4x4<f32>,
    inv_size: vec2<f32>,
    jitter_uv: vec2<f32>,
    previous_view_proj: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> frame: MotionFrame;

struct Output {
    @builtin(position) pixel: vec4<f32>,
    @location(0) previous: vec4<f32>,
};

struct Matrices {
    @location(1) a: vec4<f32>,
    @location(2) b: vec4<f32>,
    @location(3) c: vec4<f32>,
    @location(4) d: vec4<f32>,
    @location(5) pa: vec4<f32>,
    @location(6) pb: vec4<f32>,
    @location(7) pc: vec4<f32>,
    @location(8) pd: vec4<f32>,
};

@vertex
fn vs(@location(0) position: vec3<f32>, m: Matrices) -> Output {
    let world = mat4x4<f32>(m.a, m.b, m.c, m.d) * vec4<f32>(position, 1.0);
    var out: Output;
    out.pixel = frame.view_proj * world;
    out.previous = mat4x4<f32>(m.pa, m.pb, m.pc, m.pd) * vec4<f32>(position, 1.0);
    return out;
}

struct ShapeOutput {
    @builtin(position) pixel: vec4<f32>,
    @location(0) previous: vec4<f32>,
    @location(1) moving: f32,
};

@vertex
fn vs_morph(@location(0) position: vec3<f32>, m: Matrices, @location(9) previous: vec3<f32>) -> ShapeOutput {
    return project_shape(position, previous, m);
}

fn project_shape(position: vec3<f32>, previous: vec3<f32>, m: Matrices) -> ShapeOutput {
    let world = mat4x4<f32>(m.a, m.b, m.c, m.d) * vec4<f32>(position, 1.0);
    let prior = mat4x4<f32>(m.pa, m.pb, m.pc, m.pd) * vec4<f32>(previous, 1.0);
    // 局部形变与整体平移可能互相抵消。三个顶点都静止的面仍按相机重投影。
    return ShapeOutput(frame.view_proj * world, frame.previous_view_proj * prior,
                       select(0.0, 1.0, any(world.xyz != prior.xyz)));
}

fn reproject(old: vec4<f32>, pixel: vec2<f32>) -> vec4<f32> {
    if old.w <= 1e-6 || old.z < 0.0 || old.z > old.w {
        return vec4<f32>(0.0, 0.0, 0.0, -1.0);
    }
    let ndc = old.xyz / old.w;
    let previous_uv = ndc.xy * vec2<f32>(0.5, -0.5) + 0.5;
    let motion = (previous_uv + frame.jitter_uv) - pixel * frame.inv_size;
    // 用相对位移避免以半精度保存整屏绝对坐标。A=0 对应未改写的相机重投影。
    return vec4<f32>(motion, 1.0 - ndc.z, 1.0);
}

@fragment
fn fs(input: Output) -> @location(0) vec4<f32> {
    return reproject(input.previous, input.pixel.xy);
}

@fragment
fn fs_morph(input: ShapeOutput) -> @location(0) vec4<f32> {
    if input.moving == 0.0 {
        return vec4<f32>(0.0);
    }
    return reproject(input.previous, input.pixel.xy);
}
