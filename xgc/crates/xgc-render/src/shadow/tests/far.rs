//! 回放海岸同一帧第四级阳光深度，分开量几何与深度测试。只在独占诊断中改变绘制列表。
use super::super::ShadowTarget;
use crate::{
    gpu_mesh::GpuMeshCache, shadow_skin::CasterBatch, texture_bind::TextureBinding,
    visibility::Visibility, GpuContext, Mesh,
};
use std::{fs, path::PathBuf};
use wgpu::util::DeviceExt;

const SIDE: u32 = 1024;
const CASES: [&str; 8] = [
    "clear",
    "cube",
    "cylinder",
    "sphere",
    "without_sphere",
    "all",
    "scissor",
    "reject",
];

struct Replay {
    light: ShadowTarget,
    meshes: GpuMeshCache,
    visibility: Visibility,
    depth: wgpu::Texture,
    layer: wgpu::TextureView,
}

impl Replay {
    fn draw(&self, gpu: &GpuContext, case: usize) {
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        let label = CASES[case];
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
            let mask: u32 = [0, 1, 2, 4, 3, 7, 7, 7][case];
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
        ("sphere", Mesh::sphere(), 21847..32769),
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
    let replay = Replay {
        light,
        meshes,
        visibility,
        layer: texture.create_view(&Default::default()),
        depth: texture,
    };
    // 先验证实际深度，回读和写盘独立于后面的时间戳。
    for (case, label) in CASES.iter().enumerate() {
        replay.draw(&gpu, case);
        let pixels = replay.read_depth(&gpu);
        if *label == "all" {
            assert!(
                pixels == depth[depth.len() * 3 / 4..],
                "第四级深度与游戏帧不同"
            );
        }
        fs::write(out.join(format!("{label}.depth")), pixels).unwrap();
    }
    let mut timings = Vec::new();
    for round in 0..5 {
        gpu.begin_pass_timings(320).unwrap();
        for step in 0..40 {
            for i in 0..8 {
                replay.draw(&gpu, (i + step + round) % 8);
            }
        }
        let passes = gpu.finish_pass_timings().unwrap();
        assert_eq!(passes.len(), 320);
        for (i, p) in passes.iter().enumerate() {
            assert_eq!(p.label, CASES[(i + i / 8 + round) % 8]);
            timings.push((
                round,
                i / 8,
                p.label,
                p.start.as_nanos() as u64,
                p.end.as_nanos() as u64,
            ));
        }
    }
    let report =
        serde_json::json!({"device":format!("{info:?}"),"geometry":geometry,"passes":timings});
    fs::write(out.join("report.json"), report.to_string()).unwrap();
}
