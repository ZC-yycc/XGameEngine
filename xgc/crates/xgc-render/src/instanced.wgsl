
// 绑定有效记录数为 N。先存 N 个平移列，再按实例存其余三列、基色和材质。
@group(1) @binding(0)
var<storage, read> instances: array<vec4<f32>>;

@vertex
fn vs(
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    // 模型空间法线；全零 = 模型没导法线（片元退回屏幕导数）。
    @location(2) normal: vec3<f32>,
    @location(3) index: u32,
) -> SceneVsOut {
    let base = arrayLength(&instances) / 6u + 5u * index;
    let model = mat4x4<f32>(
        instances[base], instances[base + 1u], instances[base + 2u], instances[index],
    );
    var out: SceneVsOut;
    let world = model * vec4<f32>(position, 1.0);
    out.position = frame.view_proj * world;
    out.world = world.xyz;
    out.color = instances[base + 3u];
    out.material = instances[base + 4u];
    out.uv = uv;
    out.normal = normal_matrix(model) * normal;
    return out;
}
