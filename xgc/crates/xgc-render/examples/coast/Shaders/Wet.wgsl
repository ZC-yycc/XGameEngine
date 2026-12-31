// 雨后铜瓦。氧化处吸水，朝上的完整金属保留尖锐的高光。
fn xgc_surface(s: XgcSurface) -> XgcMaterial {
    let upward = smoothstep(-0.25, 0.9, s.normal.y);
    let rain = upward * s.strength;
    let oxide = 1.0 - s.material.metallic;
    let tint = s.material.albedo * (1.0 - 0.5 * rain * oxide);
    return XgcMaterial(tint, s.material.metallic, mix(s.material.roughness, 0.09, rain));
}
