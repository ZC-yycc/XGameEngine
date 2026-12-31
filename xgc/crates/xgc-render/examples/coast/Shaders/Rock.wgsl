// 海岸砂岩。低处受海水浸润，迎上的石面保留干燥的暖色。
fn xgc_surface(s: XgcSurface) -> XgcMaterial {
    let water = 1.0 - smoothstep(-0.42, -0.16, s.world.y + 0.04 * s.normal.x);
    let wet = s.strength * water;
    let tint = s.material.albedo * mix(vec3<f32>(1.0), vec3<f32>(0.23, 0.34, 0.39), wet);
    return XgcMaterial(tint, s.material.metallic, mix(s.material.roughness, 0.08, wet));
}
