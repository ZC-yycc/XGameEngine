
// 单帧最多参与着色的光源数；与 CPU 侧 `lights::MAX_LIGHTS` 一致。
const MAX_LIGHTS: u32 = 8u;

// 由带法线的专用管线在编译期置真。默认值保留没有法线时的导数回退路径。
override HAS_VERTEX_NORMALS: bool = false;

// 光源字段必须与 lights.rs 的打包顺序一致。
struct GpuLight {
    // 方向光：xyz = 光线传播方向（归一化）、w = 0；点光：xyz = 世界坐标、w = 1
    pos_type: vec4<f32>,
    // rgb = 光色，a = 强度
    color_intensity: vec4<f32>,
    // x = 这盏灯是否用方向光阴影图（1 / 0），y = 点光影响半径，
    // z = 这盏灯是否用点光立方体阴影图（1 / 0）
    shadow_params: vec4<f32>,
};

// 点光立方体阴影：灯位置（w = 远平面）+ 采样参数。
// 与 `point_shadow.rs` 的 `PointShadow::uniform_bytes` 逐字节对应（32B）。
// 六面视图投影不在这里：接收端只按方向选面，矩阵只属于阴影 pass 的每面帧缓冲。
struct PointShadow {
    // xyz = 点光世界坐标，w = 远平面（= 灯的影响半径）
    light_pos: vec4<f32>,
    // x = 近平面，y = 2 / 分辨率（3×3 采样的步长），z = 是否开启（1 / 0），w = 深度偏置
    params: vec4<f32>,
};

struct Frame {
    view_proj: mat4x4<f32>,
    // xyz = 相机世界坐标（用来把面法线朝向相机），w 预留（光源强度在 lights[] 里）
    eye: vec4<f32>,
    ambient: vec4<f32>,
    // 天空漫反射环境（E/π 口径的 L2 球谐），与 sky.rs 的 sh_project 逐项一致
    sky_sh: array<vec4<f32>, 9>,
    // x = 天空是否开启（1 / 0）
    sky_params: vec4<f32>,
    // 4 级级联的光视图投影（级联按视线方向切段）
    light_view_proj: array<mat4x4<f32>, 4>,
    // 每级的远切分距离（世界单位，沿相机视线方向）
    shadow_splits: vec4<f32>,
    // xyz = 相机视线方向（单位向量），片元用它算视线深度选层
    shadow_forward: vec4<f32>,
    // x = 阴影是否开启，y = 深度偏置，w = 级联层数
    shadow_params: vec4<f32>,
    // x = 软阴影（PCSS）的灯光尺寸，y = 级间混合带宽，z = 当前单元边长（米）
    shadow_soft: vec4<f32>,
    // x = 有效光源数，y = SceneShading。紧随其后的是有符号的水平原点单元。
    light_count: vec2<f32>,
    origin_cell: vec2<i32>,
    lights: array<GpuLight, 8>,
    point_shadow: PointShadow,
};

@group(0) @binding(0)
var<uniform> frame: Frame;

@group(0) @binding(1)
var shadow_tex: texture_depth_2d_array;

@group(0) @binding(2)
var shadow_smp: sampler_comparison;

@group(0) @binding(3)
var point_shadow_tex: texture_depth_cube;

// 预过滤环境立方体（GGX 5 级）：环境镜面项的 split-sum 第一项。
@group(0) @binding(4)
var env_cube: texture_cube<f32>;

// BRDF 积分表（x = N·V、y = roughness）：split-sum 第二项。
@group(0) @binding(5)
var brdf_lut: texture_2d<f32>;

// 环境立方体与 BRDF 表共用的线性 + Clamp 采样器。
@group(0) @binding(6)
var env_smp: sampler;

@group(2) @binding(0)
var albedo_texture: texture_2d<f32>;

@group(2) @binding(1)
var albedo_sampler: sampler;

// E/π 的球谐求值（系数里已折好余弦卷积）；基函数与 sky.rs 的 sh_basis 逐项一致。
// 实现本体在 `sky_common.wgsl`（`sky_sh`），这里只保留调用点，避免公式两份。
// 限制粗糙度下限，避免 GGX 解析拟合出现 NaN 或过亮高光。
const MIN_ROUGHNESS: f32 = 0.04;

// --- Cook-Torrance 直接光三项 ----------------------------------------------
const PI: f32 = 3.141592653589793;

fn distribution_ggx(n_dot_h: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / max(PI * d * d, 1e-6);
}

// Schlick-GGX（直接光的 k = alpha/2 形式）拆成两条可见性函数相乘。
fn smith_visibility(n_dot_v: f32, n_dot_l: f32, alpha: f32) -> f32 {
    let k = alpha * 0.5;
    let gv = n_dot_v / (n_dot_v * (1.0 - k) + k);
    let gl = n_dot_l / (n_dot_l * (1.0 - k) + k);
    return gv * gl;
}

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - clamp(cos_theta, 0.0, 1.0), 5.0);
}

// --- 方向光阴影 ---
//
// 3×3 帐篷核 PCF，中心权重大于边缘，保留小投影轮廓。
//
// 用 `textureSampleCompareLevel` 而不是 `textureSampleCompare`：后者要走隐式导数，
// 而它在片元主路径里，深度图没有 mip，本来也只需要 level 0。
//
// 软阴影（PCSS，`shadow_soft.x > 0`）与级间混合（`shadow_soft.y > 0`）都是**默认关**：
// 关着时走下面的 3×3 PCF 与硬级间切换。
//
// 半影估计与软化 PCF 用固定采样盘（poisson）。常量表 ⇒ 跨帧逐位确定 —— 截图
// 确定性是硬要求（无头截图要能逐字节复现），所以这里不用任何随机数。
const BLOCKER_TAPS: i32 = 8;
const BLOCKER_OFFSETS: array<vec2<f32>, 8> = array<vec2<f32>, 8>(
    vec2<f32>(0.0, 0.0),
    vec2<f32>(0.5278, 0.7826),
    vec2<f32>(-0.9231, 0.2345),
    vec2<f32>(0.2341, -0.9214),
    vec2<f32>(-0.4832, -0.7621),
    vec2<f32>(0.8732, -0.3412),
    vec2<f32>(-0.7823, 0.4832),
    vec2<f32>(0.1234, 0.3421),
);
const SOFT_PCF_TAPS: i32 = 12;
const SOFT_PCF_OFFSETS: array<vec2<f32>, 12> = array<vec2<f32>, 12>(
    vec2<f32>(0.0, 0.0),
    vec2<f32>(0.5278, 0.7826),
    vec2<f32>(-0.9231, 0.2345),
    vec2<f32>(0.2341, -0.9214),
    vec2<f32>(-0.4832, -0.7621),
    vec2<f32>(0.8732, -0.3412),
    vec2<f32>(-0.7823, 0.4832),
    vec2<f32>(0.1234, 0.3421),
    vec2<f32>(-0.2341, 0.9214),
    vec2<f32>(0.7621, -0.4832),
    vec2<f32>(-0.9214, -0.2341),
    vec2<f32>(0.3421, -0.8732),
);

// 一层级联里的阴影值。y = 1 表示片元落在这一层的图里（0 = 图外，按"全亮"处理，
// 否则边缘会被裁出一条黑带）。图外 / 关闭时 x 一律 1。
fn cascade_shadow_at(world_pos: vec3<f32>, cascade: u32, ndotl: f32) -> vec2<f32> {
    let light_clip = frame.light_view_proj[cascade] * vec4<f32>(world_pos, 1.0);
    let ndc = light_clip.xyz / light_clip.w;
    // NDC y 朝上、纹理 v 朝下。
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || ndc.z < 0.0 || ndc.z > 1.0) {
        return vec2<f32>(1.0, 0.0);
    }
    // 掠射角下自遮挡更严重：偏置随 N·L 变小而放大。
    let bias = frame.shadow_params.y * (1.0 + 2.0 * (1.0 - ndotl));
    let depth = ndc.z;
    let texel = 1.0 / f32(textureDimensions(shadow_tex).x);

    if (frame.shadow_soft.x > 0.0) {
        // --- PCSS：先找遮挡物，再按半影宽度做 PCF ---
        //
        // 三步：① 在一个盘里找"比片元更近"的遮挡物，求它们的平均深度；
        // ② 遮挡物离接收面越远，半影越宽（penumbra ∝ receiver - blocker）；
        // ③ 用这个宽度做 PCF。所以贴着墙根的影子硬、离墙远的影子糊 —— 这正是
        // 单一固定核做不到的。
        let search_uv = texel * (2.0 + 8.0 * frame.shadow_soft.x);
        var blocker_sum = 0.0;
        var blocker_count = 0.0;
        for (var i = 0; i < BLOCKER_TAPS; i = i + 1) {
            let coord = uv + BLOCKER_OFFSETS[i] * search_uv;
            if (coord.x < 0.0 || coord.x > 1.0 || coord.y < 0.0 || coord.y > 1.0) {
                continue;
            }
            // `textureLoad` 取**原始深度**（比较采样器只能给 0/1，估不了距离）。
            // 深度数组纹理的 `textureLoad` 要 4 个参数（含 level）：没有 mip，level 恒 0。
            // 下标夹进图内 —— uv 恰好 1.0 时乘出来的下标等于宽度，越界读在 WebGPU 里
            // 返回 0，会被当成"深度 0 的遮挡物"。
            let dims = vec2<i32>(textureDimensions(shadow_tex));
            let pix = clamp(
                vec2<i32>(coord * vec2<f32>(dims)),
                vec2<i32>(i32(0)),
                dims - vec2<i32>(i32(1)),
            );
            let d = textureLoad(shadow_tex, pix, i32(cascade), 0);
            if (d < depth) {
                blocker_sum = blocker_sum + d;
                blocker_count = blocker_count + 1.0;
            }
        }
        if (blocker_count < 0.5) {
            return vec2<f32>(1.0, 1.0);
        }
        let blocker = blocker_sum / blocker_count;
        // 正交光下"遮挡物到接收面的距离"就用深度差近似（光沿 -forward 看，
        // 深度差与沿光距离差只差一个常数倍，收进 light size 里）。
        let penumbra = clamp(
            (depth - blocker) * frame.shadow_soft.x * 12.0,
            texel,
            texel * 24.0,
        );
        var sum = 0.0;
        for (var i = 0; i < SOFT_PCF_TAPS; i = i + 1) {
            let offset = SOFT_PCF_OFFSETS[i] * penumbra;
            sum = sum + textureSampleCompareLevel(
                shadow_tex,
                shadow_smp,
                uv + offset,
                i32(cascade),
                depth - bias,
            );
        }
        return vec2<f32>(sum / f32(SOFT_PCF_TAPS), 1.0);
    }

    // 线性比较采样器本身有半纹素过渡。每轴使用中心更集中的 1:6:1 核，
    // 平移小数 f 后四点权重是 (1-f, 6-5f, 1+5f, f)，两两合并后仍为四次比较采样。
    let grid = uv * f32(textureDimensions(shadow_tex).x) - 0.5;
    let f = fract(grid);
    let center = floor(grid) + 0.5;
    let a = vec2<f32>(7.0) - 6.0 * f;
    let b = vec2<f32>(1.0) + 6.0 * f;
    let lo = (center - (vec2<f32>(1.0) - f) / a) * texel;
    let hi = (center + 1.0 + f / b) * texel;
    let z = depth - bias;
    let layer = i32(cascade);
    let top = a.x * textureSampleCompareLevel(shadow_tex, shadow_smp, lo, layer, z)
            + b.x * textureSampleCompareLevel(shadow_tex, shadow_smp, vec2<f32>(hi.x, lo.y), layer, z);
    let bottom = a.x * textureSampleCompareLevel(shadow_tex, shadow_smp, vec2<f32>(lo.x, hi.y), layer, z)
               + b.x * textureSampleCompareLevel(shadow_tex, shadow_smp, hi, layer, z);
    return vec2<f32>((a.y * top + b.y * bottom) / 64.0, 1.0);
}

// 点光阴影按主轴深度与立方体深度图比较。
//
// 参考深度必须按**主轴分量**（max(|dx|,|dy|,|dz|)）算，不能直接用欧氏距离：
// 立方体深度图存的是 perspective 的 z/w，离开主轴越远同一个距离就越浅，
// 用欧氏距离会把整面墙判成"比记录还深"而越来越黑。
fn point_shadow_factor(world_pos: vec3<f32>, ndotl: f32) -> f32 {
    // 立方体阴影参数挂在帧 uniform 的 `point_shadow` 字段上（不是独立 uniform 变量）。
    if (frame.point_shadow.params.z < 0.5) {
        return 1.0;
    }
    let near = frame.point_shadow.params.x;
    let far = frame.point_shadow.light_pos.w;
    let to_frag = world_pos - frame.point_shadow.light_pos.xyz;
    let axis = max(abs(to_frag.x), max(abs(to_frag.y), abs(to_frag.z)));
    if (axis >= far || axis <= near) {
        return 1.0;
    }
    let bias = frame.point_shadow.params.w * (1.0 + 2.0 * (1.0 - ndotl));
    let ref_depth = (far / (far - near)) * (1.0 - near / axis) - bias;
    // 采样方向就是"从灯指向片元"的方向；步长按像素在立方体面上的世界尺度给。
    let dir = to_frag / max(length(to_frag), 1e-4);
    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(dir.y) > 0.9);
    let tangent = normalize(cross(up, dir));
    let bitangent = cross(dir, tangent);
    let step = frame.point_shadow.params.y;
    var sum = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let offset = tangent * (f32(x) * step) + bitangent * (f32(y) * step);
            sum = sum + textureSampleCompareLevel(
                point_shadow_tex,
                shadow_smp,
                dir + offset,
                ref_depth,
            );
        }
    }
    return sum / 9.0;
}

fn shadow_factor(world_pos: vec3<f32>, ndotl: f32) -> f32 {
    // 选层：级联按**相机视线方向的线性深度**切，splits 是世界单位。
    let count = u32(max(frame.shadow_params.w, 0.0));
    if (count == 0u || frame.shadow_params.x < 0.5) {
        return 1.0;
    }
    let view_depth = dot(world_pos - frame.eye.xyz, frame.shadow_forward.xyz);
    var cascade = count - 1u;
    for (var i = 0u; i + 1u < count; i = i + 1u) {
        if (view_depth <= frame.shadow_splits[i]) {
            cascade = i;
            break;
        }
    }

    let a = cascade_shadow_at(world_pos, cascade, ndotl);
    // --- 级间混合 ---
    //
    // 切分处两级的纹素密度差一截，硬接就是一条看得见的缝。在切分前一条薄带里
    // 把两级混起来（`shadow_soft.y` = 带宽占本级远端切分距离的比例），缝就抹平了。
    //
    // 下一级必须**重叠**着拟合：不重叠的话带里的片元落在下一级的图外，
    // `cascade_shadow_at` 返回"全亮"，混进去等于把缝抹成一圈淡影子。重叠量由
    // CPU 侧 `cascade_shadow_matrices(overlap = cascade_blend)` 给（0 时逐位一致）。
    if (frame.shadow_soft.y > 0.0 && cascade + 1u < count) {
        let split = frame.shadow_splits[cascade];
        let band = split * frame.shadow_soft.y;
        if (view_depth > split - band) {
            let b = cascade_shadow_at(world_pos, cascade + 1u, ndotl);
            if (b.y > 0.5) {
                let t = clamp((view_depth - (split - band)) / max(band, 1e-5), 0.0, 1.0);
                return mix(a.x, b.x, t);
            }
        }
    }
    return a.x;
}

// 法线使用逆转置矩阵。非均匀缩放下直接乘 model 会把法线拉歪，
// 使光照方向出错。脚本改变展示盒缩放时也必须保持正确的变换。
fn mat3_inverse(m: mat3x3<f32>) -> mat3x3<f32> {
    let a = m[0][0]; let b = m[0][1]; let c = m[0][2];
    let d = m[1][0]; let e = m[1][1]; let f = m[1][2];
    let g = m[2][0]; let h = m[2][1]; let i = m[2][2];
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    let inv_det = 1.0 / det;
    return mat3x3<f32>(
        (e * i - f * h) * inv_det, (c * h - b * i) * inv_det, (b * f - c * e) * inv_det,
        (f * g - d * i) * inv_det, (a * i - c * g) * inv_det, (c * d - a * f) * inv_det,
        (d * h - e * g) * inv_det, (b * g - a * h) * inv_det, (a * e - b * d) * inv_det,
    );
}

fn normal_matrix(model: mat4x4<f32>) -> mat3x3<f32> {
    return transpose(mat3_inverse(mat3x3<f32>(model[0].xyz, model[1].xyz, model[2].xyz)));
}

struct SceneVsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world: vec3<f32>,
    @location(2) @interpolate(flat) material: vec4<f32>,
    @location(3) uv: vec2<f32>,
    // 世界空间法线（模型导了 NORMAL 时有值）；全零 = 模型没导法线，片元退回导数叉积。
    @location(4) normal: vec3<f32>,
};

@fragment
fn fs(input: SceneVsOut) -> @location(0) vec4<f32> {
    // 模型带 NORMAL 时使用插值顶点法线，不按视线翻号，
    // 没导则退回屏幕导数叉积，它的符号是任意的，按"朝向相机"归一才让闭合网格的
    // 可见面受光。默认管线保留导数回退，带法线专用管线在编译期移除导数路径。
    let to_camera = normalize(frame.eye.xyz - input.world);
    var normal: vec3<f32>;
    if (HAS_VERTEX_NORMALS) {
        normal = normalize(input.normal);
    } else {
        normal = cross(dpdx(input.world), dpdy(input.world));
        normal = normalize(normal + vec3<f32>(0.0, 0.0, 1e-9));
        if (dot(normal, to_camera) < 0.0) {
            normal = -normal;
        }
        if (dot(input.normal, input.normal) > 1e-12) {
            normal = normalize(input.normal);
        }
    }
    // 反照率 = 基色因子 × 实体颜色 × 贴图（没贴图时采样 1×1 白纹理）。
    let base = input.color.rgb * textureSample(albedo_texture, albedo_sampler, input.uv).rgb;
    let mapped = xgc_sample_maps(XgcSurface(input.world, normal, input.uv, to_camera,
        XgcMaterial(base, input.material.x, input.material.y), input.material.w,
        frame.origin_cell, frame.shadow_soft.z), input.material.z);
    normal = mapped.normal;
    let surface = xgc_select_surface(mapped, input.material.z);
    let albedo = surface.albedo;
    let metallic = clamp(surface.metallic, 0.0, 1.0);
    let roughness = clamp(surface.roughness, MIN_ROUGHNESS, 1.0);
    // 共用蒙皮、实例、材质覆盖与纹理采样，显示实际送入光照计算的值。
    switch u32(frame.light_count.y) {
        case 1u: { return vec4<f32>(albedo, 1.0); }
        case 2u: { return vec4<f32>(normal * 0.5 + vec3<f32>(0.5), 1.0); }
        case 3u: { return vec4<f32>(vec3<f32>(metallic), 1.0); }
        case 4u: { return vec4<f32>(vec3<f32>(roughness), 1.0); }
        case 5u: {
            let cell = floor(input.uv * 8.0);
            let odd = fract((cell.x + cell.y) * 0.5) > 0.0;
            return vec4<f32>(select(vec3<f32>(0.055, 0.09, 0.15), vec3<f32>(0.75, 0.82, 0.9), odd), 1.0);
        }
        default: {}
    }
    let n_dot_v = max(dot(normal, to_camera), 1e-4);
    // 绝缘体的基础反射率 4%；金属的 F0 = 自身反照率（有色镜面反射）。
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let alpha_g = roughness * roughness;
    // 环境项①把全局 ambient 当作均匀环境辐射，镜面按菲涅尔加权。
    let f_env = fresnel_schlick(n_dot_v, f0);
    var light = frame.ambient.rgb * (albedo * (1.0 - metallic) + f_env);
    if (frame.sky_params.x > 0.5) {
        // 环境项②为天空 IBL。漫反射用 L2 球谐（E/π），镜面用 split-sum
        // —— 预过滤立方体（GGX 5 级，按粗糙度选 mip）+ BRDF 积分表。
        //
        // 为什么不用 SH 求反射：L2 球谐只有 9 个系数，高光会被抹成一大片钝光，
        // 彩色介质面上会浮出偏蓝的假高光（帧 150 像素对照实测过）。
        let f_rough = f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(1.0 - n_dot_v, 5.0);
        let kd_env = (vec3<f32>(1.0) - f_rough) * (1.0 - metallic);
        light = light + sky_sh(SkySH(frame.sky_sh), normal) * albedo * kd_env;
        let reflected = reflect(-to_camera, normal);
        let env_spec = textureSampleLevel(env_cube, env_smp, reflected, roughness * ENV_MAX_LOD).rgb;
        let brdf = textureSampleLevel(brdf_lut, env_smp, vec2<f32>(n_dot_v, roughness), 0.0).rg;
        light = light + env_spec * (f0 * brdf.x + brdf.y);
    }
    // 场景光源：方向光 / 点光混排，按盏累加（GGX + Smith + Schlick，漫反射扣 (1-F)）。
    //
    // 只有一盏方向光时这就是老路径：`to_light = normalize(-dir)`、`atten = 1`、
    // radiance 的乘子与阴影采样都和单光源版本逐位一致（证据帧因此逐字节不变）。
    let light_count = u32(max(frame.light_count.x, 0.0));
    for (var i = 0u; i < MAX_LIGHTS; i = i + 1u) {
        if (i >= light_count) {
            break;
        }
        let source = frame.lights[i];
        var to_light: vec3<f32>;
        var atten = 1.0;
        if (source.pos_type.w < 0.5) {
            // 方向光：pos_type.xyz 存的是**传播方向**，表面指向光源要取反。
            to_light = normalize(-source.pos_type.xyz);
        } else {
            // 点光：范围外整盏跳过；范围末段用 smoothstep 收边，别切一刀硬边。
            let to_point = source.pos_type.xyz - input.world;
            let distance = length(to_point);
            let range = source.shadow_params.y;
            if (range <= 0.0 || distance >= range) {
                continue;
            }
            to_light = to_point / max(distance, 1e-4);
            let fade = 1.0 - smoothstep(0.8, 1.0, distance / range);
            atten = fade / (1.0 + 0.09 * distance + 0.032 * distance * distance);
        }
        let n_dot_l = max(dot(normal, to_light), 0.0);
        if (n_dot_l <= 0.0) {
            // 背光面既没有贡献，也没法算半程向量（to_light + to_camera 可能抵消成零向量）。
            continue;
        }
        // 方向光阴影与点光阴影是两个独立标记：同一帧里最多一盏方向光查 CSM、
        // 最多一盏点光查立方体图。
        var shade = 1.0;
        if (source.shadow_params.x > 0.5) {
            shade = shadow_factor(input.world, n_dot_l);
        } else if (source.shadow_params.z > 0.5) {
            shade = point_shadow_factor(input.world, n_dot_l);
        }
        // π 校准。场景 intensity 是按 Lambert 直乘手调的，
        // 把 π 并进 radiance，漫反射回到「intensity × 白面 ≈ 1.0」的观感。
        let radiance = source.color_intensity.rgb * source.color_intensity.a * atten * PI;
        let half_dir = normalize(to_light + to_camera);
        let n_dot_h = max(dot(normal, half_dir), 0.0);
        let v_dot_h = max(dot(to_camera, half_dir), 0.0);
        let d_term = distribution_ggx(n_dot_h, alpha_g);
        let g_term = smith_visibility(n_dot_v, n_dot_l, alpha_g);
        let f_term = fresnel_schlick(v_dot_h, f0);
        let specular = d_term * g_term * f_term / max(4.0 * n_dot_v * n_dot_l, 1e-4);
        let kd = (vec3<f32>(1.0) - f_term) * (1.0 - metallic);
        let diffuse = kd * albedo / PI;
        light = light + (diffuse + specular) * radiance * n_dot_l * shade;
    }
    // 保留线性 HDR；整帧只在 tone_map.wgsl 里做一次 ACES。
    return vec4<f32>(light, input.color.a);
}
