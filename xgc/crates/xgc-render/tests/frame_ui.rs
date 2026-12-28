//! 正式帧入口必须把屏幕空间 UI 合成在三维场景之后。

use xgc_render::{GpuContext, GpuResource, MeshCache, Renderer, ResourceDesc, ResourceUsage};
use xgc_world::{GlobalTransform, Material, MeshRenderer, UiElement, UiLayout, World};

#[test]
fn frame_composites_ui_after_scene() {
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let desc = ResourceDesc::texture2d(
        "frame-ui-target",
        "rgba8unorm-srgb",
        16,
        16,
        vec![ResourceUsage::ColorAttachment],
    );
    let resource = context.create_resource(&desc).unwrap();
    let GpuResource::Texture(texture) = resource else {
        panic!("frame UI target 不是纹理");
    };
    let mut world = World::new();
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
    world.spawn((
        UiElement {
            offset_max: [16.0; 2],
            background: [0.0, 1.0, 0.0, 0.5],
            corner_radius: 0.0,
            ..UiElement::default()
        },
        UiLayout::default(),
    ));

    let mut renderer = Renderer::new(MeshCache::new("."));
    let stats = renderer.render(&context, &texture, &world).unwrap();
    assert_eq!(stats.draws, 1);
    assert_eq!(stats.draw_calls, 1);
    assert_eq!(stats.ui_draws, 1);
    assert_eq!(stats.passes, 3, "HDR 场景、tone-map、UI 必须是三个阶段");
    let pixels = context.read_texture_rgba8(&texture, 16, 16).unwrap();
    let center = 4 * (8 * 16 + 8);
    let pixel = &pixels[center..center + 4];
    // 本用例只钉"UI 合成在场景之后"：场景红被绿色半透明盖住后，绿升、红降、蓝仍暗。
    assert!(
        pixel[1] > 150 && pixel[0] < 230 && pixel[2] < 95,
        "HUD 必须在三维场景之后按 alpha 合成，实际 {pixel:?}"
    );
    assert_eq!(pixel[3], 255);
}

#[test]
fn opaque_ui_stays_outside_scene_tone_map() {
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let desc = ResourceDesc::texture2d(
        "frame-ui-display-space",
        "rgba8unorm-srgb",
        8,
        8,
        vec![ResourceUsage::ColorAttachment],
    );
    let GpuResource::Texture(texture) = context.create_resource(&desc).unwrap() else {
        panic!("frame UI target 不是纹理");
    };
    let authored = [0.25, 0.5, 0.75, 1.0];
    let mut world = World::new();
    world.spawn((
        UiElement {
            offset_max: [8.0; 2],
            background: authored,
            corner_radius: 0.0,
            ..UiElement::default()
        },
        UiLayout::default(),
    ));
    let mut renderer = Renderer::new(MeshCache::new("."));
    let stats = renderer.render(&context, &texture, &world).unwrap();
    assert_eq!(stats.passes, 3, "空 HDR 场景清屏、tone-map 后才画 UI");

    let pixels = context.read_texture_rgba8(&texture, 8, 8).unwrap();
    let center = 4 * (4 * 8 + 4);
    let expected = xgc_render::srgb_encode([authored[0], authored[1], authored[2]])
        .map(|value| (value * 255.0).round() as u8);
    for (axis, want) in expected.into_iter().enumerate() {
        let got = pixels[center + axis];
        assert!(
            (i16::from(got) - i16::from(want)).abs() <= 1,
            "UI 作者色只许做 sRGB 编码，不得经过 ACES：通道 {axis} 实际 {got}，期望 {want}"
        );
    }
    assert_eq!(pixels[center + 3], 255);
}

#[test]
fn ui_draws_explicit_layout_and_skips_elements_without_layout() {
    let context = GpuContext::headless().expect("需要可用 GPU 适配器");
    let target = context
        .create_resource(&ResourceDesc::texture2d(
            "explicit-layout",
            "rgba8unorm",
            8,
            4,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let texture = target.as_texture().unwrap();
    let mut world = World::new();
    world.spawn((UiElement {
        background: [1.0, 0.0, 0.0, 1.0],
        offset_max: [8.0, 4.0],
        corner_radius: 0.0,
        ..UiElement::default()
    },));
    world.spawn((UiLayout {
        rect: [1.0, 1.0, 5.0, 2.0],
        clip: [3.0, 0.0, 2.0, 2.0],
        visible: true,
    },));
    let mut renderer = Renderer::new(MeshCache::new("."));
    assert_eq!(
        renderer
            .render_ui(&context, texture, &world, &Default::default())
            .unwrap(),
        1
    );
    let pixels = context.read_texture_rgba8(texture, 8, 4).unwrap();
    for (index, pixel) in pixels.chunks_exact(4).enumerate() {
        let expected = if index / 8 == 1 && (3..5).contains(&(index % 8)) {
            [255; 4]
        } else {
            [0; 4]
        };
        assert_eq!(pixel, expected, "像素 ({}, {})", index % 8, index / 8);
    }
}

#[test]
fn game_and_shot_use_committed_hud_geometry_without_changing_hit_layout() {
    use xgc_world::{Command, Component, Parent, Value};

    let context = GpuContext::headless().expect("需要可用 GPU 适配器");
    let mut renderer = Renderer::new(MeshCache::new("."));
    let mut world = World::new();
    // 固定步已按 32×16 完成命中。脚本随后加宽血条，并打开父裁剪。
    let viewport = [0.0, 0.0, 32.0, 16.0];
    let panel_hit = UiLayout {
        rect: [16.0, 8.0, 8.0, 6.0],
        clip: viewport,
        visible: true,
    };
    let panel = world.spawn((
        UiElement {
            anchor_min: [0.5; 2],
            anchor_max: [0.5; 2],
            offset_max: [8.0, 6.0],
            clip_children: false,
            ..UiElement::default()
        },
        panel_hit,
    ));
    let panel_id = world.entity(panel).unwrap();
    let fill_hit = UiLayout {
        rect: [18.0, 9.0, 2.0, 4.0],
        clip: viewport,
        visible: true,
    };
    let fill = world.spawn((
        Parent { entity: panel_id },
        UiElement {
            offset_min: [2.0, 1.0],
            offset_max: [4.0, 5.0],
            background: [0.0, 1.0, 0.0, 1.0],
            corner_radius: 0.0,
            ..UiElement::default()
        },
        fill_hit,
    ));
    let set_ui = |entity, field: &str, value| Command::SetField {
        entity,
        component: UiElement::ID,
        field: field.into(),
        value,
    };
    let grow = set_ui(
        world.entity(fill).unwrap(),
        "offset_max",
        Value::Vec2([13.0, 5.0]),
    );
    let clip = set_ui(panel_id, "clip_children", Value::Bool(true));
    let hide = set_ui(panel_id, "visible", Value::Bool(false));
    for (commands, visible) in [(vec![grow, clip], true), (vec![hide], false)] {
        let plan = world.plan(commands);
        world.apply(&plan).unwrap();
        let state = (world.state_hash(), world.revision());

        for (width, height, shot) in [(32, 16, false), (48, 24, true)] {
            let target = context
                .create_resource(&ResourceDesc::texture2d(
                    "committed-hud",
                    "rgba8unorm-srgb",
                    width,
                    height,
                    vec![ResourceUsage::ColorAttachment],
                ))
                .unwrap();
            let texture = target.as_texture().unwrap();
            let (entry, stats) = if shot {
                (
                    "render_shot",
                    renderer.render_shot(&context, texture, &world, &Default::default()),
                )
            } else {
                (
                    "render_game",
                    renderer.render_game(&context, texture, &world, &Default::default()),
                )
            };
            let stats = stats.unwrap();
            assert_eq!(world.get::<UiLayout>(panel), Some(&panel_hit), "{entry}");
            assert_eq!(world.get::<UiLayout>(fill), Some(&fill_hit), "{entry}");
            assert_eq!((world.state_hash(), world.revision()), state, "{entry}");

            let pixels = context.read_texture_rgba8(texture, width, height).unwrap();
            // 父面板从视口中心向右占 8 像素，血条从第 2 像素起，右端应被父边界截断。
            let xs = width / 2 + 2..width / 2 + 8;
            let ys = height / 2 + 1..height / 2 + 5;
            for y in 0..height {
                for x in 0..width {
                    let expected = if visible && xs.contains(&x) && ys.contains(&y) {
                        [0, 255, 0, 255]
                    } else {
                        [0, 0, 0, 255]
                    };
                    let index = 4 * (y * width + x) as usize;
                    assert_eq!(
                        pixels[index..index + 4],
                        expected,
                        "{entry} {width}×{height}，父可见 {visible}，像素 ({x}, {y})"
                    );
                }
            }
            assert_eq!(stats.ui_draws, usize::from(visible), "{entry}");
        }
    }
}
