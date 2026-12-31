// 世界空间的岩层纹理跨越模型边界。强度同时控制颜色与粗糙度。
fn xgc_surface(s: XgcSurface) -> XgcMaterial {
    let phase = xgc_world_uv(s, 8).x * 652.0 * 6.283185307;
    let layer = 0.5 + 0.5 * sin(18.0 * s.world.y + 2.4 * sin(phase));
    let stone = mix(vec3<f32>(0.12, 0.08, 0.05), vec3<f32>(0.83, 0.49, 0.26), layer);
    let base = s.material.albedo * mix(vec3<f32>(1.), stone, s.strength);
    return XgcMaterial(base, s.material.metallic, mix(s.material.roughness, 0.93, s.strength));
}
