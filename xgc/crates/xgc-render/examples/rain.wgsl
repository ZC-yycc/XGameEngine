// 迎雨面受湿，基色变深，表面反射变锐。金属度仍由原始材质决定。
fn xgc_surface(s: XgcSurface) -> XgcMaterial {
    let facing = max(dot(s.normal, normalize(vec3<f32>(0.25, 1.0, 0.2))), 0.0);
    let pooling = 0.5 + 0.5 * sin(1.9 * s.world.x + 0.65 * cos(s.world.z * 3.0));
    let wet = smoothstep(0.1, 0.7, facing) * (0.55 + 0.45 * pooling);
    let color = s.material.albedo * mix(1.0, 0.44, wet);
    return XgcMaterial(color, s.material.metallic, mix(s.material.roughness, 0.09, wet));
}
