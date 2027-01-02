//! 使用生产着色器中的函数逐点验证菲涅尔反射率和视角点积。计算测试只检查数值精度。
use super::{GpuContext, INSTANCED_WGSL};

fn sample_grid(probe: &str, entry: &str, count: u32, stride: u64) -> Option<(GpuContext, Vec<u8>)> {
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return None;
    };
    let device = context.device();
    let limits = device.limits();
    if limits.max_storage_buffers_per_shader_stage == 0
        || limits.max_compute_workgroup_size_x < 64
        || limits.max_compute_workgroups_per_dimension < 1025
    {
        eprintln!("skip: 设备无法运行计算探针");
        return None;
    }
    let label = Some(entry);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label,
        source: wgpu::ShaderSource::Wgsl(format!("{INSTANCED_WGSL}\n{probe}").into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label,
        layout: None,
        module: &module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    });
    let size = u64::from(count) * stride;
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let data = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let staging = buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 7,
            resource: data.as_entire_binding(),
        }],
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label });
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label,
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&data, 0, &staging, 0, size);
    context.queue().submit([encoder.finish()]);
    let bytes = context.map_readback(&staging).unwrap().to_vec();
    Some((context, bytes))
}

#[test]
fn schlick_reflectance_matches_double_precision() {
    let probe = r#"
@group(0) @binding(7) var<storage, read_write> samples: array<vec4<f32>>;
@compute @workgroup_size(64)
fn reflectance_grid(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= arrayLength(&samples) { return; }
    let cosine = (f32(id.x) - 1.0) / 65536.0;
    let rgb = fresnel_schlick(cosine, vec3<f32>(0.0, 0.04, 0.6));
    samples[id.x] = vec4<f32>(rgb, fresnel_schlick(cosine, vec3<f32>(1.0)).x);
}
"#;
    // 加上区间两侧各一个越界点，模拟归一化点积的舍入误差。
    let count = 65539u32;
    let Some((context, bytes)) = sample_grid(probe, "reflectance_grid", count, 16) else {
        return;
    };
    let mut maximum = [0.0f64; 4];
    let mut squared = [0.0f64; 4];
    let mut nearest = [0; 4];
    let mut previous = [1.0f32; 4];
    for (i, row) in bytes.chunks_exact(16).enumerate() {
        let cosine = ((i as f64 - 1.0) / 65536.0).clamp(0., 1.);
        for (k, f0) in [0.0f32, 0.04, 0.6, 1.0].into_iter().enumerate() {
            let actual = f32::from_le_bytes(row[k * 4..k * 4 + 4].try_into().unwrap());
            let reference = f64::from(f0) + (1.0 - f64::from(f0)) * (1.0 - cosine).powi(5);
            let error = (f64::from(actual) - reference).abs();
            assert!(
                actual.is_finite() && error <= 1e-6,
                "{i} {f0} {actual} {reference}"
            );
            assert!(actual <= previous[k] && actual >= f0);
            previous[k] = actual;
            maximum[k] = maximum[k].max(error);
            squared[k] += error * error;
            nearest[k] += usize::from(actual == reference as f32);
        }
    }
    let rms = squared.map(|s| (s / f64::from(count)).sqrt());
    let info = context.adapter_info();
    let report = serde_json::json!({
        "gpu":info.name, "backend":format!("{:?}", info.backend),
        "count":count, "maximum":maximum, "rms":rms, "nearest":nearest,
        "digest": xgc_asset::content_digest(&bytes)
    });
    println!("XGC_SCHLICK {report}");
}

#[test]
fn view_cosine_matches_measured_vectors_and_double_precision() {
    let count = 65539;
    // 前三个来自实窗出现色阶变化的像素。其余样本包含正面、背面和掠射角。
    // 回读参与运算的六个原始分量，避免把 CPU 和 GPU 归一化差异算到点积。
    let probe = r#"
@group(0) @binding(7) var<storage, read_write> samples: array<vec4<f32>>;
@compute @workgroup_size(64)
fn view_grid(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if 2u * i >= arrayLength(&samples) { return; }
    let t = f32(i) * 0.0000958738;
    var n = normalize(vec3<f32>(sin(13.0*t), cos(7.0*t), cos(t)));
    var v = normalize(vec3<f32>(cos(11.0*t), sin(5.0*t), sin(t)));
    switch i {
        case 0u: {
            n = bitcast<vec3<f32>>(vec3<u32>(3207708026u, 3207790876u, 1043231058u));
            v = bitcast<vec3<f32>>(vec3<u32>(3206929048u, 1038888760u, 1061208797u));
        }
        case 1u: {
            n = bitcast<vec3<f32>>(vec3<u32>(3202393145u, 1062131769u, 1053383000u));
            v = bitcast<vec3<f32>>(vec3<u32>(3202285992u, 1053229356u, 1062197768u));
        }
        case 2u: {
            n = bitcast<vec3<f32>>(vec3<u32>(1062170091u, 3201239665u, 1054420981u));
            v = bitcast<vec3<f32>>(vec3<u32>(3186997798u, 3198280565u, 1064364677u));
        }
        default: {}
    }
    samples[2u*i] = vec4<f32>(n, view_cosine(n, v));
    samples[2u*i+1u] = vec4<f32>(v, max(dot(n, v), 1e-4));
}
"#;
    let Some((context, bytes)) = sample_grid(probe, "view_grid", count, 32) else {
        return;
    };
    let mut maximum = [0.0f64; 2];
    let mut squared = [0.0f64; 2];
    let mut nearest = [0; 2];
    let mut points = Vec::new();
    let mut floor = 0;
    for (i, row) in bytes.chunks_exact(32).enumerate() {
        let field = |j: usize| f32::from_le_bytes(row[4 * j..4 * j + 4].try_into().unwrap());
        let exact = (0..3)
            .map(|j| f64::from(field(j)) * f64::from(field(j + 4)))
            .sum::<f64>();
        assert!(exact.is_finite() && exact.abs() < 1.00001);
        let reference = exact.max(f64::from(1e-4f32));
        let results = [field(3), field(7)];
        for (j, actual) in results.into_iter().enumerate() {
            let error = (f64::from(actual) - reference).abs();
            assert!(
                actual >= 1e-4 && error <= 2e-7,
                "{i} {j} {actual} {reference}"
            );
            maximum[j] = maximum[j].max(error);
            squared[j] += error * error;
            nearest[j] += usize::from(actual == reference as f32);
        }
        if exact <= 0.0 {
            assert_eq!(results[0], 1e-4);
            floor += 1;
        }
        if i < 3 {
            points.push(results.map(f32::to_bits));
        }
    }
    assert!((10000..55000).contains(&floor));
    let info = context.adapter_info();
    let report = serde_json::json!({
        "gpu":info.name, "backend":format!("{:?}", info.backend), "count":count, "floor":floor,
        "maximum":maximum, "rms":squared.map(|s| (s / f64::from(count)).sqrt()), "nearest":nearest,
        "points":points, "digest":xgc_asset::content_digest(&bytes)
    });
    println!("XGC_VIEW_COSINE {report}");
}
