// 每个实例恰好一个矩形，按提交顺序混合。背景、边框和字形共用绑定。
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) rect: vec4<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
    @location(2) @interpolate(flat) border_color: vec4<f32>,
    @location(3) @interpolate(flat) style: vec3<f32>,
    @location(4) uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) i: u32, @location(0) rect: vec4<f32>,
      @location(1) color: vec4<f32>, @location(2) border: vec4<f32>,
      @location(3) uv: vec4<f32>, @location(4) params: vec4<f32>) -> Varying {
    let corner = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    let point = rect.xy + corner * rect.zw;
    let ndc = (point / params.zw * 2.0 - 1.0) * vec2<f32>(1., -1.);
    return Varying(vec4<f32>(ndc, 0., 1.), rect, color, border,
                   vec3<f32>(params.xy, uv.z), uv.xy + corner * uv.zw);
}

@fragment
fn image(input: Varying) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, input.uv) * input.color;
}

@fragment
fn overlay(input: Varying) -> @location(0) vec4<f32> {
    if (input.style.z > 0.) {
        let coverage = textureSampleLevel(tex, samp, input.uv, 0.).r;
        return vec4<f32>(input.color.rgb, input.color.a * coverage);
    }
    // 圆角矩形采用一个像素的抗锯齿过渡带，内缩计算边框覆盖率。
    if (input.style.x > 0.0 || input.style.y > 0.0) {
        let half = input.rect.zw * 0.5;
        let local = input.position.xy - (input.rect.xy + half);
        let r = min(input.style.x, min(half.x, half.y));
        let q = abs(local) - (half - vec2<f32>(r, r));
        let distance = length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
        let fill = 1.0 - smoothstep(-0.5, 0.5, distance);
        if (input.style.y > 0.0) {
            let inner = 1.0 - smoothstep(-0.5, 0.5, distance + input.style.y);
            let border = max(fill - inner, 0.0);
            let weight = border / max(fill, 1e-5);
            let rgb = mix(input.color.rgb, input.border_color.rgb, weight);
            let alpha = input.color.a * inner + input.border_color.a * border;
            return vec4<f32>(rgb, alpha);
        }
        return vec4<f32>(input.color.rgb, input.color.a * fill);
    }
    return input.color;
}
