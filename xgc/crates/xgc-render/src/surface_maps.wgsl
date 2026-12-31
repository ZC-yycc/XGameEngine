// 在按材质分支之前取导数。相邻实例即使使用不同贴图，也按本像素的 UV 密度选级。
fn xgc_sample_maps(s: XgcSurface, tag: f32) -> XgcSurface {
    let dx = dpdx(s.uv);
    let dy = dpdy(s.uv);
    let wx = dpdx(s.world);
    let wy = dpdy(s.world);
    let row = u32(tag) >> 16u;
    if row == 0u { return s; }
    let layers = xgc_rows[row];
    let scale = bitcast<f32>(layers.w);
    let uv = s.uv * scale;
    var result = s;
    if layers.x != 0u {
        let sample = textureSampleGrad(xgc_map_albedo, albedo_sampler, uv,
            i32(layers.x - 1u), dx * scale, dy * scale);
        result.material.albedo *= sample.rgb;
    }
    if layers.z != 0u {
        let mr = textureSampleGrad(xgc_map_metallic_roughness, albedo_sampler, uv,
            i32(layers.z - 1u), dx * scale, dy * scale);
        result.material.roughness *= mr.g;
        result.material.metallic *= mr.b;
    }
    let det = dx.x * dy.y - dx.y * dy.x;
    if layers.y != 0u && abs(det) > 1e-20 {
        let texel = textureSampleGrad(xgc_map_normal, albedo_sampler, uv,
            i32(layers.y - 1u), dx * scale, dy * scale).xyz;
        let detail = clamp((texel * 255.0 - vec3<f32>(128.0)) / 127.0,
            vec3<f32>(-1.0), vec3<f32>(1.0));
        // 切线投影到插值法线的垂面上，镜像 UV 按实际副切线选择手性。
        let tu = (wx * dy.y - wy * dx.y) * sign(det);
        let tv = (wy * dx.x - wx * dy.x) * sign(det);
        let n = s.normal;
        let planar = tu - n * dot(n, tu);
        if dot(planar, planar) > 1e-30 && dot(detail, detail) > 1e-8 &&
            (dot(detail.xy, detail.xy) > 1e-10 || detail.z < 0.0) {
            let tangent = normalize(planar);
            let side = cross(n, tangent);
            let bitangent = side * select(-1.0, 1.0, dot(side, tv) >= 0.0);
            result.normal = normalize(tangent * detail.x + bitangent * detail.y + n * detail.z);
        }
    }
    return result;
}
