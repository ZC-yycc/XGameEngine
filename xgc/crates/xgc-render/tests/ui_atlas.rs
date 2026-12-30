//! 一段文本中途换页时，前半段必须仍采样原页。
use xgc_render::{GpuContext, GpuResource, MeshCache, Renderer, ResourceDesc, ResourceUsage};
use xgc_world::{UiElement, UiLayout, World};

#[test]
fn atlas_rollover_preserves_first_visible_glyph() {
    let gpu = GpuContext::headless().unwrap();
    let desc = ResourceDesc::texture2d(
        "glyph",
        "rgba8unorm-srgb",
        512,
        512,
        vec![ResourceUsage::ColorAttachment],
    );
    let GpuResource::Texture(tex) = gpu.create_resource(&desc).unwrap() else {
        unreachable!()
    };
    let draw = |text: &str| {
        let mut renderer = Renderer::new(MeshCache::new("."));
        let mut world = World::new();
        world.spawn((
            UiElement {
                offset_max: [512.; 2],
                text: text.into(),
                text_size: 480.,
                wrap: false,
                text_align: "left".into(),
                text_valign: "top".into(),
                background: [0.; 4],
                text_color: [1.; 4],
                ..Default::default()
            },
            UiLayout::default(),
        ));
        gpu.clear_texture_rgba(&tex, [0.; 4]).unwrap();
        renderer
            .render_ui(&gpu, &tex, &world, &Default::default())
            .unwrap();
        let pixels = gpu.read_texture_rgba8(&tex, 512, 512).unwrap();
        pixels
            .chunks_exact(512 * 4)
            .flat_map(|line| line[..160 * 4].iter().copied())
            .collect::<Vec<_>>()
    };
    let first = draw("M");
    assert!(first.contains(&255) && first.contains(&0));
    let many = draw("M   ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789");
    assert!(first == many, "同一行后续字形换页覆盖了首字形");
}

#[test]
fn frame_statistics_count_physical_ui_draws_after_batching() {
    let gpu = GpuContext::headless().unwrap();
    let desc = ResourceDesc::texture2d(
        "hud-stats",
        "rgba8unorm-srgb",
        128,
        64,
        vec![ResourceUsage::ColorAttachment],
    );
    let GpuResource::Texture(target) = gpu.create_resource(&desc).unwrap() else {
        unreachable!()
    };
    let mut renderer = Renderer::new(MeshCache::new("."));
    let mut world = World::new();
    for i in 0..4 {
        world.spawn((
            UiElement {
                offset_min: [i as f32 * 24., 0.],
                offset_max: [i as f32 * 24. + 24., 40.],
                background: [1.; 4],
                text: "J".into(),
                ..Default::default()
            },
            UiLayout::default(),
        ));
    }
    assert_eq!(renderer.render(&gpu, &target, &world).unwrap().ui_draws, 1);
    assert_eq!(
        renderer
            .render(&gpu, &target, &World::new())
            .unwrap()
            .ui_draws,
        0
    );
}
