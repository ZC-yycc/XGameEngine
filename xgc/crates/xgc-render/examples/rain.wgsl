// 迎雨面受湿，基色变深，表面反射变锐。金属度仍由原始材质决定。
fn xgc_surface(s: XgcSurface) -> XgcMaterial {
    let facing = max(dot(s.normal, normalize(vec3<f32>(0.25, 1.0, 0.2))), 0.0);
    // 每八个单元重复，两个方向各取整数个波长，跨周期首尾相接。
    let phase = xgc_world_uv(s, 8) * vec2<f32>(310.0, 489.0) * 6.283185307;
    let pooling = 0.5 + 0.5 * sin(phase.x + 0.65 * cos(phase.y));
    let wet = smoothstep(0.1, 0.7, facing) * (0.55 + 0.45 * pooling);
    let color = s.material.albedo * mix(1.0, 0.44, wet);
    return XgcMaterial(color, s.material.metallic, mix(s.material.roughness, 0.09, wet));
}
