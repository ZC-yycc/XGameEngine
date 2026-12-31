// 源和目标都是 sRGB 视图。硬件解码后在线性空间平均，再由颜色附件编码。
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32((i << 1u) & 2u) * 2.0 - 1.0, f32(i & 2u) * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let src = textureDimensions(image, 0);
    let dst = max(src / 2u, vec2<u32>(1u));
    if all(src == dst * 2u) {
        return textureSampleLevel(image, linear_sampler, pixel.xy / vec2<f32>(dst), 0.0);
    }
    // 奇数边长和窄条按覆盖面积积分，最多 3×3 个纹素。整型端点避免越界和漏掉末行。
    let lo = vec2<u32>(pixel.xy) * src;
    let hi = lo + src;
    var sum = vec4<f32>(0.0);
    for (var y = lo.y / dst.y; y * dst.y < hi.y; y++) {
        let dy = min(hi.y, (y + 1u) * dst.y) - max(lo.y, y * dst.y);
        for (var x = lo.x / dst.x; x * dst.x < hi.x; x++) {
            let dx = min(hi.x, (x + 1u) * dst.x) - max(lo.x, x * dst.x);
            sum += textureLoad(image, vec2<i32>(i32(x), i32(y)), 0) * f32(dx * dy);
        }
    }
    return sum / f32(src.x * src.y);
}
