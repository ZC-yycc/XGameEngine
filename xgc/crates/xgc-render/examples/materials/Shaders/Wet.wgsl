// 保留模型的基色纹理。迎雨面反光更锐，背雨面仍留少量湿痕。
fn xgc_surface(s: XgcSurface) -> XgcMaterial {
    let exposure = max(0., dot(s.normal, normalize(vec3<f32>(0.3, 0.8, 0.6))));
    let wet = s.strength * (0.3 + 0.7 * exposure);
    let base = s.material.albedo * mix(vec3<f32>(1.), vec3<f32>(0.16, 0.39, 0.62), wet);
    return XgcMaterial(base, s.material.metallic, mix(s.material.roughness, 0.08, wet));
}
