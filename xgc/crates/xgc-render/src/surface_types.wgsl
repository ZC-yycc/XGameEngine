// 不透明材质的作者接口。位置和方向在世界空间，基色在线性空间。
struct XgcMaterial {
    albedo: vec3<f32>,
    metallic: f32,
    roughness: f32,
}

struct XgcSurface {
    // xz 相对当前原点，y 为海拔。保留连续坐标供法线和导数计算。
    world: vec3<f32>,
    normal: vec3<f32>,
    uv: vec2<f32>,
    to_camera: vec3<f32>,
    material: XgcMaterial,
    strength: f32,
    origin_cell: vec2<i32>,
    cell_metres: f32,
}

// 返回水平周期坐标。整数取余后再转换，负轴由 fract 归一到 [0,1)。
fn xgc_world_uv(s: XgcSurface, period_cells: i32) -> vec2<f32> {
    let period = clamp(period_cells, 1, 256);
    let base = vec2<f32>(s.origin_cell % vec2<i32>(period));
    return fract((base + s.world.xz / s.cell_metres) / f32(period));
}
