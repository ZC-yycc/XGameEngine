//! 单模型静态批次必须跟随投影变化。相机位置与世界修订都不变时，窗口尺寸仍会改变可见集。
use xgc_render::{GpuContext, GpuResource, MeshCache, Renderer, ResourceDesc, ResourceUsage};
use xgc_world::{
    Camera, GlobalTransform, Material, MeshRenderer, SceneEnvironment, SceneLight, Velocity, World,
};

static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn target(context: &GpuContext, width: u32) -> wgpu::Texture {
    let desc = ResourceDesc::texture2d(
        "static-visibility",
        "rgba8unorm",
        width,
        64,
        vec![ResourceUsage::ColorAttachment],
    );
    let GpuResource::Texture(texture) = context.create_resource(&desc).unwrap() else {
        panic!("需要颜色目标");
    };
    texture
}

#[test]
fn changing_aspect_recomputes_visibility_before_reusing_the_instance_stream() {
    let _serial = GPU.lock().unwrap();
    let Ok(context) = GpuContext::headless() else {
        return;
    };
    let mut world = World::new();
    world.set_environment(SceneEnvironment {
        lights: Vec::new(),
        ambient: [1.0; 3],
    });
    world.spawn((
        GlobalTransform::default(),
        Camera {
            active: true,
            fov_y_deg: 60.0,
            ..Default::default()
        },
    ));
    for _ in 0..2048 {
        world.spawn((
            GlobalTransform {
                position: [6.0, 0.0, -5.0],
                ..Default::default()
            },
            MeshRenderer {
                model: "builtin://cube".into(),
            },
            Material::default(),
        ));
    }
    let narrow = target(&context, 64);
    let wide = target(&context, 256);
    let mut renderer = Renderer::new(MeshCache::new("."));
    for (texture, visible) in [(&narrow, false), (&wide, true), (&narrow, false)] {
        for _ in 0..2 {
            let stats = renderer.render(&context, texture, &world).unwrap();
            assert_eq!(stats.draws, 2048);
            assert_eq!(stats.culled_instances, if visible { 0 } else { 2048 });
            assert_eq!(stats.draw_calls, usize::from(visible));
            let pixels = context
                .read_texture_rgba8(texture, texture.width(), 64)
                .unwrap();
            assert_eq!(pixels.chunks_exact(4).any(|p| p[0] != 0), visible);
        }
    }
}

fn street(caster: bool, dynamic: bool) -> World {
    let mut world = World::new();
    world.spawn((
        GlobalTransform::default(),
        Camera {
            active: true,
            fov_y_deg: 60.0,
            near: 0.1,
            far: 30.0,
        },
    ));
    let mut cube = |position, scale, base_color| {
        world.spawn((
            GlobalTransform {
                position,
                scale,
                ..Default::default()
            },
            MeshRenderer {
                model: "builtin://cube".into(),
            },
            Material {
                base_color,
                ..Default::default()
            },
        ));
    };
    cube([0.0, 0.0, -10.0], [12.0, 12.0, 0.25], [1.0; 4]);
    // 两个完全重合的方块必须仍由先绘制的红色占住深度。
    cube([1.6, 0.0, -5.0], [1.0; 3], [1.0, 0.0, 0.0, 1.0]);
    for _ in 0..2048 {
        cube([100.0, 0.0, -6.0], [1.0; 3], [1.0; 4]);
    }
    cube([1.6, 0.0, -5.0], [1.0; 3], [0.0, 1.0, 0.0, 1.0]);
    if caster {
        // 最近的右边缘仍在画面左侧，沿阳光方向的影子却正落在墙中央。
        cube([-3.4, 0.0, -4.0], [1.0; 3], [1.0; 4]);
    }
    if dynamic {
        // 空间中不增加任何网格，但强制走逐帧全量提交，给逐像素对照提供基准。
        world.spawn((Velocity::default(),));
    }
    world
}

#[test]
fn changing_sun_keeps_offscreen_casters_and_equal_depth_order() {
    let _serial = GPU.lock().unwrap();
    let Ok(context) = GpuContext::headless() else {
        return;
    };
    let texture = target(&context, 64);
    let frames = |caster, dynamic| {
        let mut world = street(caster, dynamic);
        let mut renderer = Renderer::new(MeshCache::new("."));
        [0.57, -0.57, 0.57].map(|x| {
            world.set_environment(SceneEnvironment {
                ambient: [0.1; 3],
                lights: vec![SceneLight {
                    casts_shadow: true,
                    shadow_resolution: 512,
                    ..SceneLight::directional("sun", [x, 0.0, -1.0], [1.0; 3], 1.0)
                }],
            });
            let stats = renderer.render(&context, &texture, &world).unwrap();
            assert_eq!(stats.draw_calls, 1);
            assert_eq!(stats.directional_shadow_passes, 4);
            assert_eq!(stats.directional_shadow_draw_calls, 4);
            assert_eq!(
                stats.culled_instances,
                if dynamic {
                    0
                } else {
                    2048 + usize::from(caster)
                }
            );
            assert_eq!(stats.culled_shadow_instances > 0, !dynamic);
            let rgba = context.read_texture_rgba8(&texture, 64, 64).unwrap();
            assert!(rgba.chunks_exact(4).any(|p| p[0] > p[1]));
            assert!(!rgba.chunks_exact(4).any(|p| p[0] < p[1]));
            rgba
        })
    };
    let reference = frames(true, true);
    let actual = frames(true, false);
    assert!(reference == actual, "剔除不能改变任何像素");
    assert!(actual[0] == actual[2]);
    assert!(actual[0] != actual[1]);
    let no_caster = frames(false, true);
    assert!(
        actual[0] != no_caster[0],
        "视口外投影物必须在画面内留下阴影"
    );
}
