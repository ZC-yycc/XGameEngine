//! CPU 抽取正确仍可能复用到上一帧的实例缓冲。与同机冷建的完整画面逐字节核对。

use xgc_render::{GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage};
use xgc_world::{Camera, GlobalTransform, Material, MeshRenderer, Transform, World};

#[test]
fn static_instance_buffers_follow_the_draw_list() {
    let context = GpuContext::headless().unwrap();
    let target = context
        .create_resource(&ResourceDesc::texture2d(
            "static-edits",
            "rgba8unorm-srgb",
            128,
            128,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap()
        .into_texture()
        .unwrap();
    let fixture = |red| {
        let mut world = World::new();
        world.spawn((
            GlobalTransform::from_local(&Transform {
                position: [0.0, 0.0, 4.0],
                ..Transform::default()
            }),
            Camera {
                active: true,
                ..Camera::default()
            },
        ));
        let key = world.spawn((
            GlobalTransform::from_local(&Transform::default()),
            MeshRenderer {
                model: "builtin://cube".into(),
            },
            Material {
                base_color: [red, 0.5, 0.5, 1.0],
                ..Material::default()
            },
        ));
        (world, key)
    };
    let draw = |renderer: &mut Renderer, world: &World, selected| {
        let stats = renderer
            .render_selected(&context, &target, world, selected)
            .unwrap();
        assert_eq!(stats.draw_calls, 1);
        context.read_texture_rgba8(&target, 128, 128).unwrap()
    };
    let renderer = || Renderer::new(MeshCache::new("."));
    let mut live = renderer();
    let (mut world, key) = fixture(0.25);
    let before = draw(&mut live, &world, None);
    world.get_mut::<Material>(key).unwrap().base_color[0] = 0.9;
    let changed = draw(&mut live, &world, None);
    assert!(before != changed, "材质更新没有上传实例缓冲");
    assert!(changed == draw(&mut renderer(), &world, None));
    *world.get_mut::<GlobalTransform>(key).unwrap() = GlobalTransform::from_local(&Transform {
        position: [0.75, 0.0, 0.0],
        ..Transform::default()
    });
    let moved = draw(&mut live, &world, None);
    assert!(changed != moved && moved == draw(&mut renderer(), &world, None));
    assert!(moved != draw(&mut live, &world, world.entity(key)));
    assert!(moved == draw(&mut live, &world, None));
    let (other, _) = fixture(0.25);
    assert!(before == draw(&mut live, &other, None));
}
