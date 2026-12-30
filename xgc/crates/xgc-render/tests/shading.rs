//! 诊断值经 GPU 读回核对，故意开启曝光、泛光、历史帧和选中高亮。
use xgc_render::{
    look_at_rh, mul, perspective_rh_zo, BloomSettings, GpuContext, MeshCache, Renderer,
    ResourceDesc, ResourceUsage, SceneShading, SceneView, TaaSettings,
};
use xgc_world::{GlobalTransform, Material, MeshRenderer, World};

#[test]
fn diagnostic_views_read_material_and_normal_without_lighting_or_history() {
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let resource = context
        .create_resource(&ResourceDesc::texture2d(
            "shading",
            "rgba8unorm",
            64,
            64,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let texture = resource.as_texture().unwrap();
    let eye = [0., 0., 2.];
    let camera = (
        mul(
            perspective_rh_zo(1., 1., 0.1, 10.),
            look_at_rh(eye, [0.; 3], [0., 1., 0.]),
        ),
        eye,
    );
    let mut world = World::new();
    let key = world.spawn((
        GlobalTransform::default(),
        MeshRenderer {
            model: "builtin://quad".into(),
        },
        Material {
            base_color: [0.3, 0.7, 1., 1.],
            roughness: 0.5,
            roughness_override: true,
            metallic: 0.75,
            metallic_override: true,
            ..Default::default()
        },
    ));
    let selected = world.entity(key);
    let mut renderer = Renderer::new(MeshCache::new("."));
    renderer.set_exposure(3.);
    renderer.set_bloom(BloomSettings {
        intensity: 1.,
        ..Default::default()
    });
    renderer.set_taa(TaaSettings {
        enabled: true,
        ..Default::default()
    });
    let render = |renderer: &mut Renderer, world: &World, shading| {
        let view = SceneView {
            selected,
            shading,
            ..SceneView::new(texture, camera)
        };
        renderer.render_view(&context, world, view).unwrap();
        context.read_texture_rgba8(texture, 64, 64).unwrap()
    };
    let lit = render(&mut renderer, &world, SceneShading::Lit);
    assert!(!renderer.taa_reprojection_is_reset());
    let center = 4 * (32 * 64 + 32);
    for (mode, expected) in [
        (SceneShading::BaseColor, [77, 179, 255]),
        (SceneShading::Normals, [128, 128, 255]),
        (SceneShading::Metallic, [191; 3]),
        (SceneShading::Roughness, [128; 3]),
    ] {
        let pixels = render(&mut renderer, &world, mode);
        let rgb = &pixels[center..center + 3];
        println!("{mode:?} {rgb:?}");
        assert!(
            rgb.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 1),
            "{mode:?} {rgb:?}"
        );
        assert!(renderer.taa_reprojection_is_reset());
    }
    let checks = render(&mut renderer, &world, SceneShading::UvChecker);
    let row = &checks[center - 8 * 4..center + 8 * 4];
    assert!(row.chunks_exact(4).any(|p| p[0] > 180));
    assert!(row.chunks_exact(4).any(|p| (10..20).contains(&p[0])));
    let restored = render(&mut renderer, &world, SceneShading::Lit);
    assert_eq!(lit[center..center + 4], restored[center..center + 4]);
    world.get_mut::<Material>(key).unwrap().metallic = 0.2;
    let changed = render(&mut renderer, &world, SceneShading::Metallic);
    assert!(changed[center].abs_diff(51) <= 1);
}
