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
fn moving_instances_refresh_camera_and_shadow_buffers_at_fixed_view() {
    let _serial = GPU.lock().unwrap();
    let Ok(context) = GpuContext::headless() else {
        return;
    };
    let texture = target(&context, 64);
    let mut world = street(true, false);
    world.set_environment(SceneEnvironment {
        ambient: [0.1; 3],
        lights: vec![SceneLight {
            casts_shadow: true,
            shadow_resolution: 512,
            ..SceneLight::directional("sun", [0.6, 0.0, -1.0], [1.0; 3], 1.0)
        }],
    });
    let mut keys = Vec::new();
    world.for_each::<MeshRenderer>(|key, _| keys.push(key));
    let mut renderer = Renderer::new(MeshCache::new("."));
    let mut frames = Vec::new();
    for (n, x) in [100.0, -1.5, 0.0, 0.0, 100.0].into_iter().enumerate() {
        // 一个实体进出视锥，另一个在视锥外移动，只有影子落入画面。
        world.get_mut::<GlobalTransform>(keys[2]).unwrap().position[0] = x;
        // 次帧后先只平移，再改变一个可见实例的基向量。末帧恢复原状。
        let tr = world.get_mut::<GlobalTransform>(keys[1]).unwrap();
        tr.scale = if n == 3 { [0.25, 1.8, 0.5] } else { [1.0; 3] };
        tr.rotation = if n == 3 {
            [0.0, 0.0, 0.6, 0.8]
        } else {
            [0.0, 0.0, 0.0, 1.0]
        };
        world
            .get_mut::<GlobalTransform>(*keys.last().unwrap())
            .unwrap()
            .position[1] = if x == 0.0 { 1.0 } else { 0.0 };
        let draw = |renderer: &mut Renderer| {
            let stats = renderer.render(&context, &texture, &world).unwrap();
            assert_eq!(stats.directional_shadow_draw_calls, 4);
            let pixels = context.read_texture_rgba8(&texture, 64, 64).unwrap();
            (
                stats.culled_instances,
                stats.culled_shadow_instances,
                pixels,
            )
        };
        let live = draw(&mut renderer);
        // 第一帧建立绑定，第一次移动建立实例映射。随后纯平移只上传第四列；
        // 旋转、缩放及其恢复都必须写回整条实例流。
        assert_eq!(
            renderer.last_instance_upload_bytes(),
            keys.len() * if n == 2 { 16 } else { 96 }
        );
        assert!(live == draw(&mut Renderer::new(MeshCache::new("."))));
        frames.push(live);
    }
    assert!(frames[0].0 > frames[1].0);
    assert!(frames[0].2 != frames[1].2 && frames[1].2 != frames[2].2);
    assert!(frames[2].2 != frames[3].2);
    assert!(frames[0] == frames[4]);
}

#[test]
fn position_stream_survives_pipeline_reload_and_binding_size_changes() {
    let _guard = GPU.lock().unwrap();
    let Ok(context) = GpuContext::headless() else {
        return;
    };
    let texture = target(&context, 96);
    let mut world = street(false, false);
    let mut keys = Vec::new();
    world.for_each::<MeshRenderer>(|k, _| keys.push(k));
    let mut renderer = Renderer::new(MeshCache::new("."));
    let mut extra = None;
    for (i, bytes) in [96, 96, 16, 96, 16, 96, 96, 96, 96, 16, 0]
        .into_iter()
        .enumerate()
    {
        if i < 10 {
            world.get_mut::<GlobalTransform>(keys[1]).unwrap().position[0] = -1.6 + 0.3 * i as f32;
        }
        match i {
            3 => {
                renderer
                    .set_surface_shader(
                        &context,
                        "identity",
                        include_str!("../src/surface_default.wgsl"),
                    )
                    .unwrap();
            }
            5 => {
                assert!(renderer.clear_surface_shader());
            }
            6 => {
                extra = Some(world.spawn((
                    GlobalTransform {
                        position: [0., -1., -4.],
                        ..GlobalTransform::default()
                    },
                    MeshRenderer {
                        model: "builtin://cube".into(),
                    },
                    Material::default(),
                )));
            }
            7 => {
                assert!(world.despawn(extra.take().unwrap()));
            }
            _ => {}
        }
        let read = |r: &mut Renderer| {
            r.render(&context, &texture, &world).unwrap();
            context.read_texture_rgba8(&texture, 96, 64).unwrap()
        };
        let live = read(&mut renderer);
        assert_eq!(
            renderer.last_instance_upload_bytes(),
            (keys.len() + usize::from(extra.is_some())) * bytes,
            "第 {i} 步上传范围错误"
        );
        // 用每次重建的完整列表作参照，不能和同一份增量路径相互证明。
        assert!(
            live == read(&mut Renderer::new(MeshCache::new("."))),
            "第 {i} 步实例内容错误"
        );
    }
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

#[test]
fn mixed_camera_keeps_local_slots_and_offscreen_shadows() {
    let _serial = GPU.lock().unwrap();
    let Ok(gpu) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let small = target(&gpu, 64);
    let large = target(&gpu, 192);
    let sample = |full: bool, caster: bool| {
        let mut world = World::new();
        let eye = world.spawn((
            GlobalTransform::default(),
            Camera {
                active: true,
                fov_y_deg: 60.,
                near: 0.1,
                far: 40.,
            },
        ));
        if full {
            world.spawn((Velocity::default(),));
        }
        world.set_environment(SceneEnvironment {
            ambient: [0.18; 3],
            lights: vec![SceneLight {
                casts_shadow: true,
                shadow_resolution: 512,
                ..SceneLight::directional("sun", [0.57, 0., -1.], [1.; 3], 1.0)
            }],
        });
        let mut keys = Vec::new();
        // 模型交错创建，两组各有不同的空洞与尾数，测试局部槽号与全局实体行的区别。
        for i in 0..2051 {
            let (position, scale, color) = match i {
                0 => ([0., 0., -10.], [12., 12., 0.25], [1.; 4]),
                32 => ([1.6, 0., -5.], [1.; 3], [1., 0., 0., 1.]),
                64 => ([1.6, 0., -5.], [1.; 3], [0., 1., 0., 1.]),
                97 => ([-1.6, 1., -5.], [1.; 3], [0., 0., 1., 1.]),
                2049 => ([0., -1., -5.], [0.7; 3], [1., 1., 0., 1.]),
                _ => ([80., 0., -5.], [0.1; 3], [1.; 4]),
            };
            keys.push(
                world.spawn((
                    GlobalTransform {
                        position,
                        scale,
                        ..Default::default()
                    },
                    MeshRenderer {
                        model: if i % 2 == 0 {
                            "builtin://cube"
                        } else {
                            "builtin://cylinder"
                        }
                        .into(),
                    },
                    Material {
                        base_color: color,
                        ..Default::default()
                    },
                )),
            );
        }
        // 一块完全位于相机左侧，仍能在可见墙面投影。
        for i in (160..176).step_by(2) {
            let tr = world.get_mut::<GlobalTransform>(keys[i]).unwrap();
            tr.position = [if caster { -3.4 } else { -12. }, 0., -4.];
            tr.scale = [1.; 3];
        }
        let mut renderer = Renderer::new(MeshCache::new("."));
        renderer.set_sample_count(1);
        let mut frames = vec![];
        for (step, width) in [64, 192, 64, 64, 64, 64, 64].into_iter().enumerate() {
            let texture = if width == 64 { &small } else { &large };
            match step {
                3 | 4 => {
                    // 数量不变，整块换到另一处。模型、材质和实体顺序不变。
                    let (show, hide) = if step == 3 { (129, 97) } else { (97, 129) };
                    world
                        .get_mut::<GlobalTransform>(keys[hide])
                        .unwrap()
                        .position[0] = 80.;
                    world
                        .get_mut::<GlobalTransform>(keys[show])
                        .unwrap()
                        .position[0] = -1.6;
                }
                5 => world.get_mut::<GlobalTransform>(eye).unwrap().position[0] = 200.,
                6 => world.get_mut::<GlobalTransform>(eye).unwrap().position[0] = 0.,
                _ => {}
            }
            renderer.begin_visibility_capture();
            let stats = renderer
                .render_game(&gpu, texture, &world, &Default::default())
                .unwrap();
            let capture = renderer.end_visibility_capture().unwrap().game.unwrap();
            assert_eq!(stats.draws, keys.len());
            assert_eq!(stats.directional_shadow_passes, 4);
            assert_eq!(
                capture.instances.iter().filter(|i| i.culled).count(),
                stats.culled_instances
            );
            if full {
                assert_eq!(stats.culled_instances, 0);
            } else if step == 5 {
                assert_eq!((stats.culled_instances, stats.draw_calls), (keys.len(), 0));
            } else {
                // 三个立方体块、一个圆柱块与模型末尾的单项，宽画面还会纳入左侧整块。
                let kept = if width == 192 && caster { 41 } else { 33 };
                assert_eq!(stats.culled_instances, keys.len() - kept, "第 {step} 步");
                assert_eq!(capture.groups, 258);
                assert!(capture.instances.iter().all(|i| i.group.is_some()));
                assert_eq!(stats.draw_calls, 2);
                let hidden = |i: usize| {
                    capture
                        .instances
                        .iter()
                        .find(|s| s.entity == world.entity(keys[i]).unwrap())
                        .unwrap()
                        .culled
                };
                assert_eq!(hidden(160), !caster || width == 64);
                assert!(!hidden(2049));
                assert_eq!(hidden(97), step == 3);
                assert_eq!(hidden(129), step != 3);
            }
            frames.push(gpu.read_texture_rgba8(texture, width, 64).unwrap());
        }
        frames
    };
    let reference = sample(true, true);
    let actual = sample(false, true);
    for (index, (left, right)) in actual.iter().zip(&reference).enumerate() {
        assert!(left == right, "第 {index} 步颜色与完整提交不同");
    }
    assert!(actual[0] == actual[2] && actual[2] == actual[4] && actual[4] == actual[6]);
    assert!(actual[2] != actual[3]);
    assert!(
        actual[0] != sample(false, false)[0],
        "视野外投射体应在墙面投影"
    );
}

#[test]
fn interleaved_shadow_meshes_keep_their_own_transforms() {
    let _serial = GPU.lock().unwrap();
    let Ok(gpu) = GpuContext::headless() else {
        return;
    };
    let texture = target(&gpu, 96);
    let draw = |order: [usize; 5], shadows| {
        let mut world = World::new();
        world.spawn((
            GlobalTransform::default(),
            Camera {
                active: true,
                fov_y_deg: 60.0,
                near: 0.1,
                far: 24.0,
            },
        ));
        world.set_environment(SceneEnvironment {
            ambient: [0.1; 3],
            lights: vec![SceneLight {
                casts_shadow: shadows,
                shadow_resolution: 512,
                ..SceneLight::directional("sun", [0.4, -0.25, -1.0], [1.0; 3], 1.0)
            }],
        });
        let mut renderer = Renderer::new(MeshCache::new("."));
        for i in order {
            let (model, position, scale) = [
                ("cube", [0., 0., -9.], [18., 12., 0.2]),
                ("sphere", [-3., -1., -6.], [1.2; 3]),
                ("cylinder", [1., 1., -5.], [0.8, 1.9, 1.]),
                ("cube", [-1.6, 1., -5.], [0.9, 1., 1.]),
                ("sphere", [2.4, -1., -5.], [0.75; 3]),
            ][i];
            world.spawn((
                GlobalTransform {
                    position,
                    scale,
                    ..Default::default()
                },
                MeshRenderer {
                    model: format!("builtin://{model}"),
                },
                Material::default(),
            ));
        }
        let stats = renderer.render(&gpu, &texture, &world).unwrap();
        assert_eq!((stats.draws, stats.draw_calls), (5, 3));
        assert_eq!(
            stats.directional_shadow_draw_calls,
            if shadows { 12 } else { 0 }
        );
        gpu.read_texture_rgba8(&texture, 96, 64).unwrap()
    };
    let interleaved = draw([0, 1, 2, 3, 4], true);
    assert!(interleaved == draw([0, 3, 2, 1, 4], true));
    assert!(interleaved != draw([0, 1, 2, 3, 4], false));
}
