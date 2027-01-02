// 位置在提交时换算为裁剪空间。颜色输入未预乘，纹理与混合使用线性预乘。
struct Vertex {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) @interpolate(flat) shape: vec2<f32>,
    @location(2) @interpolate(flat) tint: vec4<f32>,
}
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var filtering: sampler;

@vertex fn vs(@location(0) pos: vec2<f32>, @location(1) local: vec2<f32>,
              @location(2) shape: vec2<f32>, @location(3) tint: vec4<f32>) -> Vertex {
    let c = tint.rgb;
    let linear = select(pow((c + 0.055) / 1.055, vec3(2.4)), c / 12.92, c <= vec3(0.04045));
    return Vertex(vec4(pos, 0., 1.), local, shape, vec4(linear * tint.a, tint.a));
}

@fragment fn fs(v: Vertex) -> @location(0) vec4<f32> {
    // 正半径为圆端线段，零为纯色，负值为纹理。
    if v.shape.y > 0. {
        let nearest = vec2(clamp(v.local.x, 0., v.shape.x), 0.);
        return v.tint * clamp(v.shape.y + 0.5 - distance(v.local, nearest), 0., 1.);
    }
    if v.shape.y < 0. {
        if v.shape.x == 2. {
            let size = vec2<i32>(textureDimensions(source));
            let p = clamp(vec2<i32>(v.local * vec2<f32>(size)), vec2(0), size - vec2(1));
            return vec4(textureLoad(source, p, 0).rgb, 1.);
        }
        let texel = textureSampleLevel(source, filtering, v.local, 0.);
        if v.shape.x > 0. { return vec4(texel.rgb, 1.); }
        return texel * v.tint;
    }
    return v.tint;
}
