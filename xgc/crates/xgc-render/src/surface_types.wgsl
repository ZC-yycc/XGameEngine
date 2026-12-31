// 不透明材质的作者接口。位置和方向在世界空间，基色在线性空间。
struct XgcMaterial {
    albedo: vec3<f32>,
    metallic: f32,
    roughness: f32,
}

struct XgcSurface {
    world: vec3<f32>,
    normal: vec3<f32>,
    uv: vec2<f32>,
    to_camera: vec3<f32>,
    material: XgcMaterial,
    strength: f32,
}
