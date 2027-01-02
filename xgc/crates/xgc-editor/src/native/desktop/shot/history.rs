//! 用独立渲染器重放两个机位，逐帧对照正式文档的深度遮挡与时序抗锯齿。
use super::*;
use crate::{
    fixtures::static_project,
    native::Viewport,
    workspace::{Place, Side},
};
use xgc_render::{Renderer, SceneView};
use xgc_world::{Camera, GlobalTransform, Material, MeshRenderer, Script, Transform, World};

fn level(switched: bool) -> World {
    let mut world = World::new();
    let eye = Transform {
        position: [0., 0., 5.],
        ..Default::default()
    };
    let pose = GlobalTransform::from_local(&eye);
    if switched {
        world.spawn((eye, pose, Camera::default()));
    } else {
        world.spawn((
            eye,
            pose,
            Camera::default(),
            Script {
                paths: vec!["Scripts/switch.lua".into()],
            },
        ));
    }
    // 同一实体、同一机位，两个场景交换遮挡关系。红色方块始终先提交。
    for (red, size) in [(true, 1.), (false, 2.)] {
        let t = Transform {
            position: [0., 0., if red != switched { 0.85 } else { -0.85 }],
            scale: [size; 3],
            ..Default::default()
        };
        world.spawn((
            t,
            GlobalTransform::from_local(&t),
            MeshRenderer {
                model: "builtin://cube".into(),
            },
            Material {
                base_color: if red {
                    [1., 0., 0., 1.]
                } else {
                    [0., 0., 1., 1.]
                },
                ..Default::default()
            },
        ));
    }
    world
}

fn project(taa: bool) -> crate::scratch::Scratch {
    let tmp = static_project();
    let file = tmp.0.join("project.xgc");
    let mut manifest = xgc_store::load_project(&file).unwrap();
    manifest.render.taa.enabled = taa;
    manifest.render.taa.history_weight = 0.9;
    manifest.render.ssao.enabled = true;
    xgc_store::save_project(&file, &manifest).unwrap();
    for (name, switched) in [("showcase.json", false), ("empty.json", true)] {
        xgc_store::save_world(&tmp.0.join(name), &level(switched).world_data()).unwrap();
    }
    std::fs::create_dir_all(tmp.0.join("Scripts")).unwrap();
    std::fs::write(
        tmp.0.join("Scripts/switch.lua"),
        "function update(ctx) load_scene(ctx, 'empty.json') end",
    )
    .unwrap();
    // 实窗验收只导出当前测试写出的场景，不依赖预存工程，也不覆盖已有目录。
    if let Some(root) = std::env::var_os("XGC_HISTORY_OUTPUT").filter(|_| taa) {
        let out = std::path::PathBuf::from(root);
        std::fs::create_dir(&out).unwrap();
        std::fs::create_dir(out.join("Scripts")).unwrap();
        for name in [
            "project.xgc",
            "showcase.json",
            "empty.json",
            "Scripts/switch.lua",
        ] {
            std::fs::copy(tmp.0.join(name), out.join(name)).unwrap();
        }
    }
    tmp
}

fn pixels(gpu: &GpuContext, view: &Viewport) -> Vec<u8> {
    let [w, h] = view.size();
    gpu.read_texture_rgba8(view.texture(), w, h).unwrap()
}

struct Reference {
    renderer: Renderer,
    target: Viewport,
}

impl Reference {
    fn new(frame: &Snapshot<'_>, size: [u32; 2]) -> Self {
        let gpu = &frame.doc.gpu;
        Self {
            renderer: native::viewport_renderer(&frame.doc.state, gpu),
            target: Viewport::new(gpu, &frame.painter, size).unwrap(),
        }
    }

    fn compare(&mut self, frame: &mut Snapshot<'_>, game: bool) -> usize {
        let doc = &mut frame.doc;
        let view = if game {
            &doc.game.texture
        } else {
            &doc.scene.texture
        }
        .as_ref()
        .unwrap();
        let size = view.size();
        self.target.resize(&doc.gpu, &frame.painter, size).unwrap();
        let target = self.target.texture();
        let state = &mut doc.state;
        if game {
            self.renderer
                .render_game(&doc.gpu, target, state.world(), &Default::default())
                .unwrap();
        } else {
            let orbit = if state.is_playing() {
                state.play_observer().unwrap()
            } else {
                &state.scene_view().unwrap().orbit
            };
            let mut scene = SceneView::new(target, orbit.view(size));
            scene.shading = orbit.shading;
            scene.selected = state.selected();
            self.renderer
                .render_view(&doc.gpu, state.world(), scene)
                .unwrap();
        }
        let taa = state
            .project
            .as_ref()
            .unwrap()
            .manifest()
            .render
            .taa
            .enabled;
        assert_eq!(
            self.renderer.taa_history_size(),
            taa.then_some((size[0], size[1]))
        );
        let actual = pixels(&doc.gpu, view);
        let expected = pixels(&doc.gpu, &self.target);
        if game {
            let [w, h] = size;
            let at = ((h / 2 * w + w / 2) * 4) as usize;
            let blue = state.play_scene_generation() == Some(1);
            let (r, b) = (actual[at], actual[at + 2]);
            assert!(if blue { b > r } else { r > b }, "遮挡错误 r={r} b={b}");
        }
        assert_eq!(actual.len(), expected.len());
        actual
            .chunks_exact(4)
            .zip(expected.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count()
    }
}

fn draw_pair(
    gpu: GpuContext,
    fonts: &Fonts,
    state: EditorState,
    size: [u32; 2],
    split: bool,
) -> (GpuContext, usize) {
    let taa = state
        .project
        .as_ref()
        .unwrap()
        .manifest()
        .render
        .taa
        .enabled;
    let mut f = Snapshot::new(state, gpu, fonts, size).unwrap();
    let scene = f.workspace.primary(Kind::Scene);
    let game = f.workspace.primary(Kind::Game);
    if split {
        f.workspace
            .place(game, Place::Split(scene, Side::Right))
            .unwrap();
    }
    let camera = f.doc.state.world().active_camera().unwrap().0;
    f.doc.state.select(Some(camera));
    f.doc
        .state
        .scene_view()
        .unwrap()
        .orbit
        .inspect_camera([0., 0., 5.], [0., 0., -1.]);
    let mut scene_ref = Reference::new(&f, [320, 240]);
    let mut game_ref = Reference::new(&f, f.doc.game_size());
    let mut errors = 0;
    let mut preview = None;
    for i in 0..15 {
        match i {
            3 => {
                f.doc.control(Control::PlayStop).unwrap();
                f.doc.control(Control::PauseResume).unwrap();
            }
            5 => {
                f.doc.control(Control::Step).unwrap();
                assert_eq!(f.doc.state.play_scene_generation(), Some(1));
            }
            8 => f.doc.control(Control::PlayStop).unwrap(),
            11 => {
                f.doc.state.scene_view().unwrap().orbit.shading = xgc_render::SceneShading::Normals
            }
            12 => f.doc.state.scene_view().unwrap().orbit.shading = xgc_render::SceneShading::Lit,
            _ => {}
        }
        if matches!(i, 3 | 5 | 8) {
            // 即使另一个面板当前不可见，下一次显示也应从新世界开始。
            for view in [&mut scene_ref, &mut game_ref] {
                let size = view.renderer.taa_history_size();
                view.renderer.reset_taa_history();
                assert!(view.renderer.taa_reprojection_is_reset());
                assert_eq!(view.renderer.taa_history_size(), size);
            }
        }
        let show_scene = split || i % 2 == 0;
        let show_game = split || !show_scene;
        if !split {
            f.workspace
                .show(if show_scene { scene } else { game })
                .unwrap();
        }
        if i == 0 || !split {
            f.dock
                .sync(
                    &mut f.tree,
                    &mut f.workspace,
                    &mut |s, h| fonts.measure(s, h),
                    |_, _| true,
                )
                .unwrap();
        }
        if split && matches!(i, 12 | 14) {
            let id = f.workspace.state(game).game.as_ref().unwrap().size;
            f.click(f.tree.geometry(id).unwrap().visible);
            f.click(
                f.tree
                    .menu_layout()
                    .unwrap()
                    .row(if i == 12 { 6 } else { 0 })
                    .unwrap(),
            );
        }
        f.rgba().unwrap();
        let a = show_scene.then(|| scene_ref.compare(&mut f, false));
        let b = show_game.then(|| game_ref.compare(&mut f, true));
        if show_game {
            let portrait = split && (12..14).contains(&i);
            assert_eq!(
                f.doc.game_size(),
                if portrait { [720, 1280] } else { [1280, 720] }
            );
            assert_eq!(game_ref.renderer.taa_reprojection_is_reset(), !taa);
        }
        if show_scene {
            assert_eq!(
                scene_ref.renderer.taa_reprojection_is_reset(),
                !taa || i == 11
            );
            if f.doc.state.is_playing() {
                assert!(f.doc.preview.texture().is_none());
            } else {
                let actual = pixels(&f.doc.gpu, f.doc.preview.texture().unwrap());
                if preview.is_none() {
                    // 预览不叠加 HUD。首帧与相同机位及画幅的独立 Game 相同，此后只读缓存。
                    if split {
                        assert!(actual == pixels(&f.doc.gpu, &game_ref.target));
                    }
                    preview = Some(actual);
                } else {
                    assert!(preview.as_ref() == Some(&actual), "取景受其他视图影响");
                }
            }
        }
        println!(
            "width={} taa={taa} split={split} frame={i} scene_diff={a:?} game_diff={b:?}",
            size[0]
        );
        errors += a.unwrap_or(0) + b.unwrap_or(0);
    }
    (f.doc.gpu, errors)
}

#[test]
#[ignore = "需要显卡，逐帧对照两个机位的遮挡和时序历史"]
fn views_match_independent_history_across_world_changes() {
    let tmp = project(true);
    let mut gpu = GpuContext::headless().unwrap();
    assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
    let fonts = fonts::install(fonts::Sources::WithSystem).unwrap();
    let mut errors = 0;
    for size in [[1280, 720], [1440, 900], [1920, 1080]] {
        for split in [true, false] {
            let state = EditorState::open(&tmp.0).unwrap();
            let result = draw_pair(gpu, &fonts, state, size, split);
            gpu = result.0;
            errors += result.1;
        }
    }
    assert_eq!(errors, 0);
}

#[test]
#[ignore = "需要显卡，关闭 TAA 时世界切换也不创建任何历史"]
fn changing_worlds_without_taa_preserves_both_views() {
    let tmp = project(false);
    let gpu = GpuContext::headless().unwrap();
    assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
    let fonts = fonts::install(fonts::Sources::WithSystem).unwrap();
    let state = EditorState::open(&tmp.0).unwrap();
    let (_, errors) = draw_pair(gpu, &fonts, state, [1280, 720], true);
    assert_eq!(errors, 0);
}
