//! 用生产着色器的同一个函数逐点核对菲涅尔反射率。计算测试只检查数值精度。
use super::{GpuContext, INSTANCED_WGSL};

#[test]
fn schlick_reflectance_matches_double_precision() {
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let device = context.device();
    let limits = device.limits();
    if limits.max_storage_buffers_per_shader_stage == 0
        || limits.max_compute_workgroup_size_x < 64
        || limits.max_compute_workgroups_per_dimension < 1025
    {
        eprintln!("skip: 设备无法运行计算探针");
        return;
    }
    let label = Some("xgc-schlick-grid");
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
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label,
        source: wgpu::ShaderSource::Wgsl(format!("{INSTANCED_WGSL}\n{probe}").into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label,
        layout: None,
        module: &module,
        entry_point: Some("reflectance_grid"),
        compilation_options: Default::default(),
        cache: None,
    });
    // 加上区间两侧各一个越界点，模拟归一化点积的舍入误差。
    let count = 65539u32;
    let size = u64::from(count) * 16;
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
    let bytes = context.map_readback(&staging).unwrap();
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
