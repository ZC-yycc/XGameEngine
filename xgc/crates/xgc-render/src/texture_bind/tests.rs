//! 在生产着色器中测棋盘纹缩小后的亮度、亚纹素运动和放大细节。
use crate::{
    GpuContext, Mesh, MeshCache, Renderer, ResourceDesc, ResourceUsage, SceneShading, SceneView,
    TextureData,
};
use std::sync::Arc;
use xgc_world::{GlobalTransform, MeshRenderer, World};

const EDGE: u32 = 256;
const CHECKS: u32 = 64;

#[test]
fn albedo_minification_preserves_linear_mean_and_motion() {
    let Ok(gpu) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "albedo-checker",
            "rgba8unorm-srgb",
            EDGE,
            EDGE,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let texture = target.as_texture().unwrap();
    let mut mesh = Mesh::quad();
    let mut rgba = Vec::new();
    for y in 0..CHECKS {
        for x in 0..CHECKS {
            let gray = if (x + y) % 2 == 0 { 255 } else { 0 };
            rgba.extend_from_slice(&[gray, gray, gray, 255]);
        }
    }
    mesh.texture = Some(Arc::new(TextureData::from_rgba(CHECKS, CHECKS, rgba)));
    let mut meshes = MeshCache::new(".");
    let model = "checker.glb";
    assert!(meshes.insert_prefetched(model, mesh));
    let mut renderer = Renderer::new(meshes);
    let mut world = World::new();
    let key = world.spawn((
        GlobalTransform::default(),
        MeshRenderer {
            model: model.into(),
        },
    ));
    // 裁剪空间宽度 2，投影宽度为 size × EDGE / 2。只比较四边形内部。
    let mut draw = |size: f32, shift: f32, margin: u32| {
        let pose = world.get_mut::<GlobalTransform>(key).unwrap();
        pose.scale = [size, size, 1.0];
        pose.position = [shift * size / CHECKS as f32, 0.0, 0.5];
        let mut view = SceneView::new(texture, (crate::camera::IDENTITY, [0.0, 0.0, 2.0]));
        view.shading = SceneShading::BaseColor;
        let stats = renderer.render_view(&gpu, &world, view).unwrap();
        assert_eq!(stats.draws, 1);
        let rgba = gpu.read_texture_rgba8(texture, EDGE, EDGE).unwrap();
        let mut samples = Vec::new();
        for y in margin..EDGE - margin {
            for x in margin..EDGE - margin {
                samples.push(rgba[((y * EDGE + x) * 4) as usize]);
            }
        }
        samples
    };
    let near = draw(2.0, 0.0, 8);
    let mid = draw(0.45, 0.0, 104);
    let shifted = draw(0.45, 0.5, 104);
    let a = draw(0.1125, 0.0, 122);
    let b = draw(0.1125, 0.5, 122);
    let error = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(x, y)| f64::from(x.abs_diff(*y)))
            .sum::<f64>()
            / a.len() as f64
    };
    // 线性黑白等面积混合为 0.5，编码到 sRGB 后约为 188。
    let mean_error = error(&a, &vec![188; a.len()]);
    let motion = error(&a, &b);
    let mid_error = error(&mid, &vec![188; mid.len()]);
    let mid_motion = error(&mid, &shifted);
    let low = near.iter().min().unwrap();
    let high = near.iter().max().unwrap();
    eprintln!(
        "适配器 {:?}，近景 {low}..{high}，中景误差 {mid_error:.3}，运动差 {mid_motion:.3}，远景误差 {mean_error:.3}，运动差 {motion:.3}",
        gpu.adapter_info().name
    );
    assert!(*low < 145 && *high > 215);
    assert!(mean_error <= 2.0 && motion <= 1.0);
    // 中景的采样足迹约为 1.11 格，三线性过滤仍保留原级细节，不能要求恒灰。
    assert!(mid_motion < 30.0 && mid_error < 19.0);
}

#[test]
fn odd_and_thin_mips_include_the_last_texel() {
    let Ok(gpu) = GpuContext::headless() else {
        return;
    };
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "odd-albedo",
            "rgba8unorm-srgb",
            16,
            16,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let mut meshes = MeshCache::new(".");
    let mut world = World::new();
    let key = world.spawn((
        GlobalTransform {
            position: [0.0, 0.0, 0.5],
            scale: [2.0, 2.0, 1.0],
            ..Default::default()
        },
        MeshRenderer::default(),
    ));
    // 仅最右列（竖条则最下行）为白；最后一级在线性空间应为 1/3 和 1/5。
    let cases = [("strip.glb", 1, 3, 156), ("odd.glb", 5, 3, 124)];
    for (name, width, height, _) in cases {
        let mut mesh = Mesh::quad();
        for uv in &mut mesh.uvs {
            uv[0] *= 32.0;
            uv[1] *= 32.0;
        }
        let mut rgba = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let white = if width == 1 {
                    y == height - 1
                } else {
                    x == width - 1
                };
                let v = if white { 255 } else { 0 };
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        mesh.texture = Some(Arc::new(TextureData::from_rgba(width, height, rgba)));
        assert!(meshes.insert_prefetched(name, mesh));
    }
    let mut renderer = Renderer::new(meshes);
    let texture = target.as_texture().unwrap();
    for (name, _, _, gray) in cases {
        world.get_mut::<MeshRenderer>(key).unwrap().model = name.into();
        let mut view = SceneView::new(texture, (crate::camera::IDENTITY, [0.0, 0.0, 2.0]));
        view.shading = SceneShading::BaseColor;
        renderer.render_view(&gpu, &world, view).unwrap();
        let pixels = gpu.read_texture_rgba8(texture, 16, 16).unwrap();
        assert!(
            pixels.chunks_exact(4).all(|p| p[0].abs_diff(gray) <= 2),
            "{name} 实测 {}",
            pixels[0]
        );
    }
}

/// 对照组分配相同的纹理、上传同一份基色数据并等待队列，仅隔离生成各级的代价。
#[test]
#[ignore = "独占 GPU 的 Release 计时"]
fn measure_mip_upload() {
    assert!(!std::hint::black_box(cfg!(debug_assertions)));
    let gpu = GpuContext::headless().unwrap();
    let binding = super::TextureBinding::new(&gpu);
    let mut rgba = Vec::with_capacity(1024 * 1024 * 4);
    for y in 0..1024 {
        for x in 0..1024 {
            rgba.extend_from_slice(&[x as u8, y as u8, (x ^ y) as u8, 255]);
        }
    }
    let data = TextureData::from_rgba(1024, 1024, rgba);
    let sample = |generate| {
        let start = std::time::Instant::now();
        let texture = super::upload(gpu.device(), gpu.queue(), &data);
        if generate {
            binding.generate_mips(gpu.device(), gpu.queue(), &texture);
        } else {
            gpu.queue().submit([]);
        }
        gpu.device().poll(wgpu::Maintain::Wait);
        start.elapsed().as_micros()
    };
    for _ in 0..24 {
        sample(true);
        sample(false);
    }
    for round in 0..5 {
        for generate in [round % 2 != 0, round % 2 == 0] {
            let us: Vec<_> = (0..100).map(|_| sample(generate)).collect();
            println!("mip {round} {generate} {us:?}");
        }
    }
}
