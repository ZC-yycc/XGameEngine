//! Renderer 帧入口回归：空世界清黑、单实体 draw list 出一次 draw。

use xgc_render::{GpuContext, GpuResource, MeshCache, Renderer, ResourceDesc, ResourceUsage};
use xgc_world::{Camera, GlobalTransform, Material, MeshRenderer, World};

use std::sync::{Mutex, MutexGuard};

static GPU_LOCK: Mutex<()> = Mutex::new(());

fn gpu_lock() -> MutexGuard<'static, ()> {
    GPU_LOCK.lock().unwrap_or_else(|error| error.into_inner())
}

#[test]
fn empty_world_clears_and_entity_emits_one_draw() {
    let _gpu = gpu_lock();
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let desc = ResourceDesc::texture2d(
        "render-target",
        "rgba8unorm",
        4,
        4,
        vec![ResourceUsage::ColorAttachment],
    );
    let resource = context.create_resource(&desc).unwrap();
    let GpuResource::Texture(texture) = resource else {
        panic!("render target 不是纹理");
    };
    let mut renderer = Renderer::new(MeshCache::new("."));

    let empty = World::new();
    let stats = renderer.render(&context, &texture, &empty).unwrap();
    assert_eq!(stats.draws, 0);
    assert_eq!(stats.draw_calls, 0);
    assert_eq!(stats.passes, 2, "空 HDR 场景清屏后也要执行最终 tone-map");
    let pixels = context.read_texture_rgba8(&texture, 4, 4).unwrap();
    assert_eq!(&pixels[..4], &[0, 0, 0, 255]);

    let mut world = World::new();
    // 环境光拉满、不放方向光：本用例只看"一个实体是否出一次 draw"，不看光照。
    world.set_environment(xgc_world::SceneEnvironment {
        lights: Vec::new(),
        ambient: [1.0; 3],
    });
    world.spawn((
        GlobalTransform::default(),
        MeshRenderer {
            model: "builtin://quad".to_string(),
        },
        Material {
            base_color: [1.0, 0.0, 0.0, 1.0],
            roughness: 0.5,
            roughness_override: true,
            ..Material::default()
        },
    ));
    let stats = renderer.render(&context, &texture, &world).unwrap();
    assert_eq!(stats.draws, 1);
    assert_eq!(stats.draw_calls, 1);
    let pixels = context.read_texture_rgba8(&texture, 4, 4).unwrap();
    let center = 4 * (2 * 4 + 2);
    // 片元先过 ACES 曲线，期望值由 CPU 镜像现算。
    assert!(
        pixels[center] > 200 && pixels[center] > pixels[center + 1] + 30,
        "环境光应点亮红色平面：{:?}",
        &pixels[center..center + 4]
    );
    assert_eq!(pixels[center + 3], 255);

    world.spawn((
        GlobalTransform {
            position: [0.0, 0.0, 1.0],
            ..GlobalTransform::default()
        },
        Camera::default(),
    ));
    let stats = renderer.render(&context, &texture, &world).unwrap();
    assert_eq!(stats.draws, 1);
    assert_eq!(stats.draw_calls, 1);
    let pixels = context.read_texture_rgba8(&texture, 4, 4).unwrap();
    // 片元先过 ACES 曲线，期望值由 CPU 镜像现算。
    let expected = xgc_render::aces_u8(xgc_render::ambient_light(
        [1.0, 0.0, 0.0],
        0.0,
        [1.0; 3],
        1.0,
    ));
    assert_eq!(&pixels[center..center + 3], &expected);
    assert_eq!(pixels[center + 3], 255);

    let mut depth_world = World::new();
    depth_world.set_environment(xgc_world::SceneEnvironment {
        lights: Vec::new(),
        ambient: [1.0; 3],
    });
    depth_world.spawn((
        GlobalTransform {
            position: [0.0, 0.0, 0.5],
            ..GlobalTransform::default()
        },
        MeshRenderer {
            model: "builtin://quad".to_string(),
        },
        Material {
            base_color: [0.0, 1.0, 0.0, 1.0],
            roughness: 0.5,
            roughness_override: true,
            ..Material::default()
        },
    ));
    depth_world.spawn((
        GlobalTransform {
            position: [0.0, 0.0, -0.5],
            ..GlobalTransform::default()
        },
        MeshRenderer {
            model: "builtin://quad".to_string(),
        },
        Material {
            base_color: [1.0, 0.0, 0.0, 1.0],
            roughness: 0.5,
            roughness_override: true,
            ..Material::default()
        },
    ));
    depth_world.spawn((
        GlobalTransform {
            position: [0.0, 0.0, 2.0],
            ..GlobalTransform::default()
        },
        Camera::default(),
    ));
    let stats = renderer.render(&context, &texture, &depth_world).unwrap();
    assert_eq!(stats.draws, 2);
    assert_eq!(stats.draw_calls, 1, "同模型两个实体合并成一次实例化 draw");
    assert_eq!(stats.passes, 2, "场景实例化 + 最终 tone-map 各一个阶段");
    assert_eq!(renderer.gpu_mesh_count(), 1, "同一模型只上传一次");
    let pixels = context.read_texture_rgba8(&texture, 4, 4).unwrap();
    let expected = xgc_render::aces_u8(xgc_render::ambient_light(
        [0.0, 1.0, 0.0],
        0.0,
        [1.0; 3],
        1.0,
    ));
    for (axis, want) in expected.into_iter().enumerate() {
        let got = pixels[center + axis];
        assert!(
            (i16::from(got) - i16::from(want)).abs() <= 1,
            "近处绿色应挡住后画的远处红色（曲线后对表）：实际 {got}，期望 {want}"
        );
    }
    assert_eq!(pixels[center + 3], 255);
}

#[test]
fn ui_background_renders_over_target() {
    let _gpu = gpu_lock();
    use xgc_world::{UiElement, UiLayout};

    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let desc = ResourceDesc::texture2d(
        "ui-target",
        "rgba8unorm",
        4,
        4,
        vec![ResourceUsage::ColorAttachment],
    );
    let resource = context.create_resource(&desc).unwrap();
    let GpuResource::Texture(texture) = resource else {
        panic!("UI target 不是纹理");
    };
    let mut world = World::new();
    world.spawn((
        UiElement {
            background: [1.0, 0.0, 0.0, 1.0],
            // 圆角 0 才保证整块 4x4 都是实心：`UiElement::default()` 的圆角是 4，
            // 在 4x4 里会被 SDF 裁成圆，见 tests/ui_border.rs 的 AA 用例。
            corner_radius: 0.0,
            offset_max: [4.0; 2],
            ..UiElement::default()
        },
        UiLayout::default(),
    ));
    let mut renderer = Renderer::new(MeshCache::new("."));
    assert_eq!(
        renderer
            .render_ui(&context, &texture, &world, &Default::default())
            .unwrap(),
        1
    );
    let pixels = context.read_texture_rgba8(&texture, 4, 4).unwrap();
    assert_eq!(&pixels[..4], &[255, 0, 0, 255]);
}

#[test]
fn ui_focus_ring_renders_border() {
    let _gpu = gpu_lock();
    use xgc_world::{UiElement, UiInteraction, UiLayout};

    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let desc = ResourceDesc::texture2d(
        "focus-target",
        "rgba8unorm",
        8,
        8,
        vec![ResourceUsage::ColorAttachment],
    );
    let resource = context.create_resource(&desc).unwrap();
    let GpuResource::Texture(texture) = resource else {
        panic!("focus target 不是纹理");
    };
    let mut world = World::new();
    world.spawn((
        UiElement {
            offset_min: [2.0; 2],
            offset_max: [6.0; 2],
            background: [1.0, 0.0, 0.0, 1.0],
            ..UiElement::default()
        },
        UiLayout::default(),
        UiInteraction {
            focused: true,
            ..UiInteraction::default()
        },
    ));
    let mut renderer = Renderer::new(MeshCache::new("."));
    assert_eq!(
        renderer
            .render_ui(&context, &texture, &world, &Default::default())
            .unwrap(),
        2
    );
    let pixels = context.read_texture_rgba8(&texture, 8, 8).unwrap();
    // 焦点环外扩 1px、圆角 +1、2px 描边，画在背景之后。
    // 描边带外沿在 x=1..3，取自 (2, 4) —— 不要取 (0, 0)：那里在圆角外，本来就该空。
    let ring = 4 * (4 * 8 + 2);
    assert_eq!(&pixels[ring..ring + 4], &[255, 204, 51, 255]);
    let center = 4 * (4 * 8 + 4);
    // 环的内沿就在中心像素附近（外扩 1 + 描边 2 = 内圈只剩 2x2），所以中心会被
    // 描边按覆盖率混入少量边框色，此处只检查仍以红色为主。
    let center_pixel = &pixels[center..center + 4];
    assert!(
        center_pixel[0] > 200 && center_pixel[1] < 20 && center_pixel[2] < 20,
        "焦点环中心应仍是背景红，实际 {center_pixel:?}"
    );
}

#[test]
fn text_mesh_has_vertices_for_known_characters() {
    let mesh = xgc_render::text_mesh("A1", [0.0, 0.0], 4.0, [128.0, 64.0]);
    assert!(!mesh.positions.is_empty());
    let empty = xgc_render::text_mesh("中", [0.0, 0.0], 4.0, [128.0, 64.0]);
    assert!(empty.positions.is_empty());
}

#[test]
fn ui_text_renders_colored_pixels() {
    let _gpu = gpu_lock();
    use xgc_world::{UiElement, UiLayout};

    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let desc = ResourceDesc::texture2d(
        "text-target",
        "rgba8unorm",
        64,
        64,
        vec![ResourceUsage::ColorAttachment],
    );
    let resource = context.create_resource(&desc).unwrap();
    let GpuResource::Texture(texture) = resource else {
        panic!("text target 不是纹理");
    };
    let mut world = World::new();
    world.spawn((
        UiElement {
            text: "A".to_string(),
            text_size: 56.0,
            text_color: [1.0, 0.0, 0.0, 1.0],
            background: [0.0; 4],
            offset_max: [64.0; 2],
            ..UiElement::default()
        },
        UiLayout::default(),
    ));
    let mut renderer = Renderer::new(MeshCache::new("."));
    assert_eq!(
        renderer
            .render_ui(&context, &texture, &world, &Default::default())
            .unwrap(),
        1
    );
    let pixels = context.read_texture_rgba8(&texture, 64, 64).unwrap();
    assert!(pixels
        .chunks_exact(4)
        .any(|pixel| pixel[0] > 0 && pixel[1] == 0 && pixel[2] == 0));
}

#[test]
fn ppm_image_loads_and_renders_cells() {
    let _gpu = gpu_lock();
    use xgc_world::{UiElement, UiLayout};

    let path = std::env::temp_dir().join(format!(
        "xgc_image_{}_{}.ppm",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut data = b"P6\n2 2\n255\n".to_vec();
    data.extend_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255]);
    std::fs::write(&path, &data).unwrap();
    let image = xgc_render::ImageData::load_ppm(&path).unwrap();
    assert_eq!(image.width, 2);
    assert_eq!(image.height, 2);
    assert_eq!(image.cells(1, 1)[0], [0.5, 0.5, 0.5, 1.0]);

    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        std::fs::remove_file(&path).unwrap();
        return;
    };
    let desc = ResourceDesc::texture2d(
        "image-target",
        "rgba8unorm",
        16,
        16,
        vec![ResourceUsage::ColorAttachment],
    );
    let resource = context.create_resource(&desc).unwrap();
    let GpuResource::Texture(texture) = resource else {
        panic!("image target 不是纹理");
    };
    let mut world = World::new();
    world.spawn((
        UiElement {
            image_path: path.file_name().unwrap().to_str().unwrap().to_owned(),
            background: [0.0; 4],
            offset_max: [16.0; 2],
            ..UiElement::default()
        },
        UiLayout::default(),
    ));
    let mut renderer = Renderer::new(MeshCache::new(path.parent().unwrap()));
    assert_eq!(
        renderer
            .render_ui(&context, &texture, &world, &Default::default())
            .unwrap(),
        1
    );
    let pixels = context.read_texture_rgba8(&texture, 16, 16).unwrap();
    assert!(pixels.chunks_exact(4).any(|pixel| pixel[0] > 0));
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn png_image_loads_and_renders_texture() {
    let _gpu = gpu_lock();
    use xgc_world::{UiElement, UiLayout};

    let path = std::env::temp_dir().join(format!(
        "xgc_png_{}_{}.png",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let file = std::fs::File::create(&path).unwrap();
    let mut encoder = png::Encoder::new(file, 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&[
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ])
        .unwrap();
    writer.finish().unwrap();
    let image = xgc_render::ImageData::load(&path).unwrap();
    assert_eq!(image.width, 2);
    assert_eq!((image.cells(1, 1)[0][0] * 255.0) as u8, 127);
    if let Ok(context) = GpuContext::headless() {
        let desc = ResourceDesc::texture2d(
            "png-target",
            "rgba8unorm",
            16,
            16,
            vec![ResourceUsage::ColorAttachment],
        );
        let resource = context.create_resource(&desc).unwrap();
        let GpuResource::Texture(texture) = resource else {
            panic!("png target 不是纹理");
        };
        let mut world = World::new();
        world.spawn((
            UiElement {
                image_path: path.file_name().unwrap().to_str().unwrap().to_owned(),
                background: [0.0; 4],
                offset_max: [16.0; 2],
                ..UiElement::default()
            },
            UiLayout::default(),
        ));
        let mut renderer = Renderer::new(MeshCache::new(path.parent().unwrap()));
        assert_eq!(
            renderer
                .render_ui(&context, &texture, &world, &Default::default())
                .unwrap(),
            1
        );
    }
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn ui_image_preserve_keeps_aspect() {
    let _gpu = gpu_lock();
    use xgc_world::{UiElement, UiLayout};

    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let path = std::env::temp_dir().join(format!(
        "xgc_preserve_{}_{}.ppm",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut data = b"P6\n2 1\n255\n".to_vec();
    data.extend_from_slice(&[255, 0, 0, 0, 255, 0]);
    std::fs::write(&path, &data).unwrap();
    let desc = ResourceDesc::texture2d(
        "preserve-target",
        "rgba8unorm",
        16,
        16,
        vec![ResourceUsage::ColorAttachment],
    );
    let resource = context.create_resource(&desc).unwrap();
    let GpuResource::Texture(texture) = resource else {
        panic!("preserve target 不是纹理");
    };
    let mut world = World::new();
    world.spawn((
        UiElement {
            image_path: path.file_name().unwrap().to_str().unwrap().to_owned(),
            image_mode: "preserve".to_string(),
            background: [0.0; 4],
            offset_max: [16.0; 2],
            ..UiElement::default()
        },
        UiLayout::default(),
    ));
    let mut renderer = Renderer::new(MeshCache::new(path.parent().unwrap()));
    assert_eq!(
        renderer
            .render_ui(&context, &texture, &world, &Default::default())
            .unwrap(),
        1
    );
    let pixels = context.read_texture_rgba8(&texture, 16, 16).unwrap();
    assert_eq!(&pixels[..4], &[0, 0, 0, 0], "上下应留黑边");
    let center = 4 * (8 * 16 + 8);
    eprintln!(
        "pixels center {:?} top {:?} y4 {:?}",
        &pixels[center..center + 4],
        &pixels[..4],
        &pixels[4 * (4 * 16 + 8)..4 * (4 * 16 + 8) + 4]
    );
    assert!(pixels[center] > 0 || pixels[center + 1] > 0);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn cover_uv_crops_wide_source() {
    let uv = xgc_render::cover_uv([4.0, 1.0], [16.0, 16.0]);
    assert!((uv[0] - 0.375).abs() < 1e-6);
    assert!((uv[2] - 0.25).abs() < 1e-6);
    let tall = xgc_render::cover_uv([1.0, 4.0], [16.0, 16.0]);
    assert!((tall[1] - 0.375).abs() < 1e-6);
    assert!((tall[3] - 0.25).abs() < 1e-6);
}

#[test]
fn ui_clip_scissors_background() {
    let _gpu = gpu_lock();
    use xgc_world::{UiElement, UiLayout};

    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let desc = ResourceDesc::texture2d(
        "clip-target",
        "rgba8unorm",
        16,
        16,
        vec![ResourceUsage::ColorAttachment],
    );
    let resource = context.create_resource(&desc).unwrap();
    let GpuResource::Texture(texture) = resource else {
        panic!("clip target 不是纹理");
    };
    let mut world = World::new();
    let parent = world.spawn((UiElement {
        offset_max: [8.0; 2],
        clip_children: true,
        ..UiElement::default()
    },));
    world.spawn((
        xgc_world::Parent {
            entity: world.entity(parent).unwrap(),
        },
        UiElement {
            offset_max: [16.0; 2],
            background: [1.0, 0.0, 0.0, 1.0],
            corner_radius: 0.0,
            ..UiElement::default()
        },
        UiLayout::default(),
    ));
    let mut renderer = Renderer::new(MeshCache::new("."));
    renderer
        .render_ui(&context, &texture, &world, &Default::default())
        .unwrap();
    let pixels = context.read_texture_rgba8(&texture, 16, 16).unwrap();
    assert_eq!(&pixels[..4], &[255, 0, 0, 255]);
    let outside = 4 * (12 * 16 + 12);
    assert_eq!(&pixels[outside..outside + 4], &[0, 0, 0, 0]);
}

#[test]
fn text_wraps_when_width_is_tight() {
    let mesh = xgc_render::text_mesh_wrapped("AB", [0.0, 0.0], 8.0, [128.0, 128.0], 20.0);
    assert!(!mesh.positions.is_empty());
    let min = mesh
        .positions
        .iter()
        .fold(f32::MAX, |min, position| min.min(position[1]));
    let max = mesh
        .positions
        .iter()
        .fold(f32::MIN, |max, position| max.max(position[1]));
    assert!(max - min > 0.05, "换行后应出现两行高度：{min}..{max}");
}

#[test]
fn instanced_slot_growth_within_power_of_two_capacity_does_not_overrun() {
    let _gpu = gpu_lock();
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let desc = ResourceDesc::texture2d(
        "instanced-growth-target",
        "rgba8unorm",
        64,
        64,
        vec![ResourceUsage::ColorAttachment],
    );
    let resource = context.create_resource(&desc).unwrap();
    let GpuResource::Texture(texture) = resource else {
        panic!("render target 不是纹理");
    };
    let mut renderer = Renderer::new(MeshCache::new("."));
    let mut world = World::new();
    world.set_environment(xgc_world::SceneEnvironment {
        lights: Vec::new(),
        ambient: [1.0; 3],
    });
    world.spawn((
        GlobalTransform {
            position: [0.0, 0.0, 8.0],
            ..GlobalTransform::default()
        },
        Camera::default(),
    ));
    let spawn_cube = |world: &mut World, x: f32| {
        world.spawn((
            GlobalTransform {
                position: [x, 0.0, 0.0],
                ..GlobalTransform::default()
            },
            MeshRenderer {
                model: "builtin://cube".to_string(),
            },
            Material::default(),
        ));
    };
    // 13 个实例 → 1248 B（记 2048 B 容量）；再长到 16 个 → 1536 B 仍在 2048 B 内。
    // 若缓冲实际只有 1248 B，第二次 write_buffer 会越界触发 wgpu 校验错误。
    for index in 0..13 {
        spawn_cube(&mut world, -3.0 + index as f32 * 0.45);
    }
    let first = renderer.render(&context, &texture, &world).unwrap();
    assert_eq!(first.draws, 13);
    for index in 13..16 {
        spawn_cube(&mut world, -3.0 + index as f32 * 0.45);
    }
    let second = renderer.render(&context, &texture, &world).unwrap();
    assert_eq!(second.draws, 16);
}

#[test]
fn ui_background_rounds_corners() {
    let _gpu = gpu_lock();
    use xgc_world::{UiElement, UiLayout};

    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let desc = ResourceDesc::texture2d(
        "round-target",
        "rgba8unorm",
        16,
        16,
        vec![ResourceUsage::ColorAttachment],
    );
    let resource = context.create_resource(&desc).unwrap();
    let GpuResource::Texture(texture) = resource else {
        panic!("round target 不是纹理");
    };
    let mut world = World::new();
    world.spawn((
        UiElement {
            offset_max: [16.0; 2],
            background: [1.0, 0.0, 0.0, 1.0],
            corner_radius: 8.0,
            ..UiElement::default()
        },
        UiLayout::default(),
    ));
    let mut renderer = Renderer::new(MeshCache::new("."));
    renderer
        .render_ui(&context, &texture, &world, &Default::default())
        .unwrap();
    let pixels = context.read_texture_rgba8(&texture, 16, 16).unwrap();
    assert_eq!(&pixels[..4], &[0, 0, 0, 0], "圆角外应透明");
    let center = 4 * (8 * 16 + 8);
    assert_eq!(&pixels[center..center + 4], &[255, 0, 0, 255]);
}
