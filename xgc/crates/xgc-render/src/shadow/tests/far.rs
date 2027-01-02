//! 回放海岸同一帧第四级阳光深度，分开量几何与深度测试。只在独占诊断中改变绘制列表。
use super::super::ShadowTarget;
use crate::{
    gpu_mesh::GpuMeshCache, shadow_skin::CasterBatch, texture_bind::TextureBinding,
    visibility::Visibility, GpuContext, Mesh,
};
use std::{fs, path::PathBuf};
use wgpu::util::DeviceExt;

const SIDE: u32 = 1024;
const CASES: [(&str, u32); 8] = [
    ("clear", 0),
    ("cube", 1),
    ("cylinder", 2),
    ("sphere", 4),
    ("without_sphere", 3),
    ("all", 7),
    ("scissor", 7),
    ("reject", 7),
];

// 诊断只换索引。经纬采样均取自原来的顶点，保留绕序、两侧接缝和 4×4 遍历顺序。
const PROXIES: [(&str, u32, u32); 8] = [
    ("north", 1, 1),
    ("poles", 1, 1),
    ("r12s32", 2, 1),
    ("r24s16", 1, 2),
    ("r12s16", 2, 2),
    ("r8s16", 3, 2),
    ("r6s8", 4, 4),
    ("r4s8", 6, 4),
];

pub(super) fn proxy(name: &str, dy: u32, dx: u32) -> Mesh {
    let mut mesh = Mesh::sphere();
    let (height, width) = (24 / dy, 32 / dx);
    mesh.indices.clear();
    for top in (0..height).step_by(4) {
        for left in (0..width).step_by(4) {
            for y in top..(top + 4).min(height) {
                for x in left..left + 4 {
                    let a = y * dy * 33 + x * dx;
                    let b = a + dy * 33;
                    // 北极位置重合，南极因 sin(π) 的舍入有微小差异，分别检验。
                    if y != 0 || !matches!(name, "north" | "poles") {
                        mesh.indices.extend_from_slice(&[a, a + dx, b]);
                    }
                    if y + 1 != height || name != "poles" {
                        mesh.indices.extend_from_slice(&[a + dx, b + dx, b]);
                    }
                }
            }
        }
    }
    mesh
}

#[test]
fn reduced_shadow_indices_keep_original_grid_vertices() {
    let original = Mesh::sphere();
    assert_eq!(proxy("north", 1, 1), original);
    for (name, dy, dx) in PROXIES {
        let mesh = proxy(name, dy, dx);
        assert_eq!(mesh.positions, original.positions);
        let triangles = match name {
            "north" => 1504,
            "poles" => 1472,
            _ => 2 * (24 / dy) * (32 / dx),
        };
        assert_eq!(mesh.indices.len(), triangles as usize * 3);
        assert!(mesh.indices.iter().all(|&i| i < 825));
        for y in (0..=24).step_by(dy as usize) {
            if y > 0 || !matches!(name, "north" | "poles") {
                assert!(mesh.indices.contains(&(y * 33)));
            }
            if y < 24 || name != "poles" {
                assert!(mesh.indices.contains(&(y * 33 + 32)));
            }
        }
    }
}

struct Replay {
    light: ShadowTarget,
    meshes: GpuMeshCache,
    visibility: Visibility,
    depth: wgpu::Texture,
    layer: wgpu::TextureView,
}

impl Replay {
    fn draw(&mut self, gpu: &GpuContext, (label, mask): (&'static str, u32)) {
        let key = if PROXIES.iter().any(|p| p.0 == label) {
            label
        } else {
            "sphere"
        };
        self.light.batches[2].mesh_key = key.into();
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        let far = if label == "reject" { 0. } else { 1. };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.layer,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(far),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: gpu.pass_timestamps(label),
                occlusion_query_set: None,
            });
            if label == "scissor" {
                pass.set_scissor_rect(SIDE / 2, SIDE / 2, 1, 1);
            }
            if mask != 0 {
                let slots = std::array::from_fn::<_, 3, _>(|i| {
                    if mask & (1 << i) == 0 {
                        0..0
                    } else {
                        self.light.batches[i].slots.clone()
                    }
                });
                let draws = self.light.draw_casters(
                    &mut pass,
                    &self.light.frame_slots[3].bind,
                    self.visibility.shadow(Some(3)),
                    &slots,
                    &self.meshes,
                );
                assert_eq!(draws, mask.count_ones() as usize);
            }
        }
        gpu.queue().submit(Some(encoder.finish()));
        // 单独结束，避免相邻通道的设备执行重叠。墙钟不计入通道时间。
        let _ = gpu.device().poll(wgpu::Maintain::Wait);
    }

    fn read_depth(&self, gpu: &GpuContext) -> Vec<u8> {
        let buffer = gpu.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("fourth-depth"),
            size: u64::from(SIDE * SIDE * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::ImageCopyTexture {
                texture: &self.depth,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::DepthOnly,
            },
            wgpu::ImageCopyBuffer {
                buffer: &buffer,
                layout: wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(SIDE * 4),
                    rows_per_image: Some(SIDE),
                },
            },
            self.depth.size(),
        );
        gpu.queue().submit(Some(encoder.finish()));
        let data = gpu.map_readback(&buffer).unwrap();
        data.to_vec()
    }
}

#[test]
#[ignore = "需要独占 Measure、Release 和 32,768 体海岸同一帧的第四级深度与矩阵"]
fn measure_far_depth() {
    if cfg!(debug_assertions) {
        panic!("请使用 Release");
    }
    let path = PathBuf::from(std::env::var_os("XGC_FAR_CAPTURE").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_FAR_OUT").unwrap());
    fs::create_dir(&out).unwrap();
    let frame = fs::read(path.with_extension("frame")).unwrap();
    let casters = fs::read(path.with_extension("casters")).unwrap();
    let depth = fs::read(path.with_extension("depth")).unwrap();
    assert_eq!(
        (frame.len(), casters.len(), depth.len()),
        (1008, 32769 * 64, 4 * 1024 * 1024 * 4)
    );
    let mut gpu = GpuContext::headless_with_timestamps().unwrap();
    let info = gpu.adapter_info().clone();
    assert_eq!(info.backend, wgpu::Backend::Vulkan);
    assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
    let mut light = ShadowTarget::new(&gpu, [SIDE, 1]);
    let device = gpu.device();
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("replay-casters"),
        contents: &casters,
        usage: wgpu::BufferUsages::STORAGE,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("replay-casters"),
        layout: &light.instance_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    });
    light.instance_buffer = Some((buffer, bind));
    // 帧参数中四个投影从第 256 字节开始，第四个对应 [448,512)。
    let matrix = std::array::from_fn(|i| {
        f32::from_le_bytes(frame[448 + 4 * i..452 + 4 * i].try_into().unwrap())
    });
    light.write_frame(&gpu, 3, matrix);
    let mut visibility = Visibility::default();
    visibility.prepare(&gpu, 32769, matrix);
    let textures = TextureBinding::new(&gpu);
    let mut meshes = GpuMeshCache::new();
    let mut geometry = Vec::new();
    for (name, mesh, slots) in [
        ("cube", Mesh::cube(), 0..10924),
        ("cylinder", Mesh::cylinder(), 10924..21847),
        // 全量参考仍含 32 个北极退化面，north 使用运行时实际生成的网格。
        ("sphere", proxy("full", 1, 1), 21847..32769),
    ] {
        let m = meshes.upload(&gpu, name, &mesh, &textures);
        geometry.push([m.vertices, m.indices, slots.end - slots.start]);
        light.batches.push(CasterBatch {
            mesh_key: name.into(),
            slots,
            palette: None,
        });
    }
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fourth-layer"),
        size: wgpu::Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut cases = CASES.to_vec();
    let mut proxies = Vec::new();
    for (name, dy, dx) in PROXIES {
        let mesh = if name == "north" {
            Mesh::sphere()
        } else {
            proxy(name, dy, dx)
        };
        let m = meshes.upload(&gpu, name, &mesh, &textures);
        proxies.push((name, m.indices / 3));
        cases.push((name, 7));
    }
    let mut replay = Replay {
        light,
        meshes,
        visibility,
        layer: texture.create_view(&Default::default()),
        depth: texture,
    };
    // 先验证实际深度，回读和写盘独立于后面的时间戳。
    for &case in &cases {
        let label = case.0;
        replay.draw(&gpu, case);
        let pixels = replay.read_depth(&gpu);
        if label == "all" {
            assert!(
                pixels == depth[depth.len() * 3 / 4..],
                "第四级深度与游戏帧不同"
            );
        }
        fs::write(out.join(format!("{label}.depth")), pixels).unwrap();
    }
    // 把球体单独画一次，避免其他模型遮住覆盖变化。这些读回不计时。
    for (label, ..) in PROXIES {
        replay.draw(&gpu, (label, 4));
        fs::write(
            out.join(format!("{label}-sphere.depth")),
            replay.read_depth(&gpu),
        )
        .unwrap();
    }
    let mut timings = Vec::new();
    let count = cases.len();
    let steps = count * 3;
    for round in 0..5 {
        gpu.begin_pass_timings((count * steps) as u32).unwrap();
        for step in 0..steps {
            for i in 0..count {
                replay.draw(&gpu, cases[(i + step + round) % count]);
            }
        }
        let passes = gpu.finish_pass_timings().unwrap();
        assert_eq!(passes.len(), count * steps);
        for (i, p) in passes.iter().enumerate() {
            assert_eq!(p.label, cases[(i + i / count + round) % count].0);
            timings.push((
                round,
                i / count,
                p.label,
                p.start.as_nanos() as u64,
                p.end.as_nanos() as u64,
            ));
        }
    }
    let report = serde_json::json!({"device":format!("{info:?}"),"geometry":geometry,"proxies":proxies,"passes":timings});
    fs::write(out.join("report.json"), report.to_string()).unwrap();
}
