//! 用工程原件只读检查实际显示的两张 GPU 纹理，撤销栈和来源文件均保持不变。
use super::{fixture, ground, GROUND};
use crate::app::hierarchy_tests::{
    egui,
    gpu::{frames_at, press},
    text,
    unsaved::click,
    EditorApp, EditorState,
};
use std::{fs, path::PathBuf, time::Instant};

#[test]
fn lit_scene_current_candidate_and_studio_do_not_create_history() {
    let (tmp, mut ui) = fixture();
    let file = tmp.0.join("Resources/BlueGloss.mat");
    let bytes = fs::read(&file).unwrap();
    let before = ui.app.state.world().world_data();
    for label in ["Concrete.mat", "BlueGloss.mat", "Scene A/B"] {
        click(&mut ui, label);
    }
    let view = ui.frame(vec![]);
    text(&view, "Current #12");
    text(&view, "Preview #12");
    text(&view, "Capture Again");
    click(&mut ui, "Studio");
    text(&ui.frame(vec![]), "Shared sphere");
    click(&mut ui, "Cancel");
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
    assert_eq!(ui.app.state.world().world_data(), before);
    assert_eq!(fs::read(file).unwrap(), bytes);
}

#[test]
fn lit_material_target_sources_and_discard_do_not_rewrite_assets() {
    let (tmp, mut ui) = fixture();
    let path = tmp.0.join("Resources/BlueGloss.mat");
    let before = fs::read(&path).unwrap();
    let data = ui.app.state.world().world_data();
    click(&mut ui, "Concrete.mat");
    click(&mut ui, "BlueGloss.mat");
    let view = ui.frame(vec![]);
    text(&view, "Shared sphere");
    text(&view, "Target #12");
    text(&view, "Roughness 0.35");
    text(&view, "Entity override 0.90");
    click(&mut ui, "Cancel");
    assert_eq!(ui.app.state.world().world_data(), data);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT，只读 XGame"]
fn lit_material_three_widths() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut state = EditorState::load(&root, false).unwrap();
        state.select(Some(GROUND));
        let before = ground(&state).clone();
        let mut app = EditorApp::new(state, Default::default());
        app.field_query = "render.material".into();
        let mut frame = frames_at(w, h, Instant::now);
        let path = |tag: &str| out.join(format!("{tag}-{w}.png"));
        press(w, &mut frame, &mut app, "Concrete.mat", None);
        press(
            w,
            &mut frame,
            &mut app,
            "BlueGloss.mat",
            Some(&path("concrete")),
        );
        for (tag, next) in [
            ("blue", "PolishedMetal.mat"),
            ("metal", "Dock Right"),
            ("side", "Maximize"),
            ("max", "Cancel"),
        ] {
            frame(&mut app, vec![], None);
            let view = frame(&mut app, vec![], Some(&path(tag))).0;
            let images = view
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Mesh(mesh)
                        if matches!(mesh.texture_id, egui::TextureId::User(_))
                            && shape.clip_rect.contains(mesh.calc_bounds().center()) =>
                    {
                        Some(mesh.texture_id)
                    }
                    _ => None,
                })
                .collect::<std::collections::HashSet<_>>();
            assert!(
                images.len() >= if tag == "max" { 2 } else { 3 },
                "缺少默认球或目标网格的独立受光纹理 {w} {tag}: {images:?}"
            );
            text(&view, "Shared sphere");
            text(&view, "Target #12");
            if tag == "blue" {
                let row = text(&view, "Entity override 0.90");
                assert!(row.y < h as f32 - 35., "{w} {row:?}");
            }
            press(w, &mut frame, &mut app, next, None);
            assert_eq!(ground(&app.state), &before);
            assert!(!app.state.is_dirty() && !app.state.can_undo());
        }
    }
}

// 每个参照单独建渲染器，按绑定后的 GUID 取材质，排除文件名、同版本世界、重复使用球体等造成的假一致。
#[test]
#[ignore = "需要 GPU，独立取景并读取原生纹理，核对覆盖、切换、损坏与恢复"]
fn lit_material_pixels_match_each_binding_and_refresh() {
    use crate::resource_ops::Binding;
    use eframe::{egui_wgpu, wgpu};
    use xgc_world::{GlobalTransform, Material, MeshRenderer, World};
    let (tmp, mut ui) = fixture();
    let app = &mut ui.app;
    let data = app.state.world().world_data();
    let gpu = xgc_render::GpuContext::headless().unwrap();
    let mut painter = egui_wgpu::Renderer::new(
        gpu.device(),
        wgpu::TextureFormat::Rgba8Unorm,
        None,
        1,
        false,
    );
    app.ensure_viewport([720, 400], &mut painter, || gpu);
    let file = tmp.0.join("Resources/BlueGloss.mat");
    let bytes = fs::read(&file).unwrap();
    let mut initial = None;
    for case in ["blue", "concrete", "bad", "rewritten", "restored"] {
        let asset = if case == "concrete" {
            "Resources/Concrete.mat"
        } else {
            "Resources/BlueGloss.mat"
        };
        if case == "bad" {
            fs::write(&file, "broken").unwrap();
        }
        if case == "rewritten" {
            fs::write(
                &file,
                "(base_color:(0.8,0.05,0.1,1.0),metallic:0.8,roughness:0.2)",
            )
            .unwrap();
        }
        if case == "restored" {
            fs::write(&file, &bytes).unwrap();
        }
        let now = Instant::now();
        app.open_resources(Binding::Material, Some(GROUND), Some(asset.into()));
        app.prepare_material_preview(&mut painter);
        let ctx = &app.viewport.as_ref().unwrap().context;
        ctx.device().poll(wgpu::Maintain::Wait);
        eprintln!("{case} material preview incl GPU wait {:?}", now.elapsed());
        let targets = app.material_targets.as_ref().unwrap();
        let [w, h] = [targets.mesh.0.width(), targets.mesh.0.height()];
        let read = |t: &wgpu::Texture| ctx.read_texture_rgba8(t, w, h).unwrap();
        let sphere = read(&targets.sphere.0);
        let mesh = read(&targets.mesh.0);
        if case == "bad" {
            assert!(app.windows.picker.as_ref().unwrap().lit.is_none());
            continue;
        }
        let reference = if case == "concrete" {
            ground(&app.state).asset.as_str()
        } else {
            super::BLUE
        };
        let mut expected = |model: &str, transform: GlobalTransform, mut mat: Material| {
            mat.asset = reference.into();
            let mut world = World::new();
            world.spawn((
                MeshRenderer {
                    model: model.into(),
                },
                transform,
                mat,
            ));
            let (picture, id) = EditorApp::viewport_texture(ctx, &mut painter, [w, h]);
            app.project_renderer(ctx)
                .render_shot(ctx, &picture, &world, &Default::default())
                .unwrap();
            let rgba = read(&picture);
            painter.free_texture(&id);
            rgba
        };
        let pose = GlobalTransform {
            scale: [24., 1., 24.],
            ..Default::default()
        };
        let shared = expected("builtin://sphere", Default::default(), Default::default());
        let target = expected("builtin://cube", pose, ground(&app.state).clone());
        let diff = |a: &[u8], b: &[u8]| {
            a.chunks_exact(4)
                .zip(b.chunks_exact(4))
                .filter(|(x, y)| x != y)
                .count()
        };
        assert_eq!(diff(&sphere, &shared), 0);
        assert_eq!(diff(&mesh, &target), 0);
        assert!(diff(&sphere, &mesh) > 1000);
        if case == "blue" {
            let mut inherited = ground(&app.state).clone();
            inherited.roughness_override = false;
            let raw = expected("builtin://cube", pose, inherited);
            let count = diff(&mesh, &raw);
            eprintln!("roughness override changed {count} pixels out of {}", w * h);
            assert!(count > 100);
            initial = Some((sphere, mesh));
        } else if let Some((a, b)) = &initial {
            assert_eq!(diff(&sphere, a) == 0, case == "restored");
            assert_eq!(diff(&mesh, b) == 0, case == "restored");
        }
    }
    assert_eq!(app.state.world().world_data(), data);
    assert!(!app.state.is_dirty() && !app.state.can_undo());
    assert_eq!(fs::read(file).unwrap(), bytes);
}

#[test]
#[ignore = "需要 GPU，移除目标网格、撤销、从预览中的损坏材质恢复"]
fn lit_material_repair_and_missing_mesh() {
    use xgc_reflect::Component;
    let (tmp, ui) = fixture();
    let mut app = ui.app;
    let file = tmp.0.join("Resources/BlueGloss.mat");
    let original = fs::read(&file).unwrap();
    let mut frame = frames_at(1280, 720, Instant::now);
    app.state
        .remove_component(GROUND, xgc_world::MeshRenderer::ID.0)
        .unwrap();
    press(1280, &mut frame, &mut app, "Concrete.mat", None);
    // 默认停靠区先布局，再由本帧视口准备纹理。下一帧展示失败原因。
    frame(&mut app, vec![], None);
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    text(
        &frame(&mut app, vec![], Some(&out.join("missing.png"))).0,
        "No primary mesh",
    );
    press(1280, &mut frame, &mut app, "Cancel", None);
    app.state.undo().unwrap();
    press(1280, &mut frame, &mut app, "Concrete.mat", None);
    press(1280, &mut frame, &mut app, "BlueGloss.mat", None);
    fs::write(&file, "broken").unwrap();
    press(1280, &mut frame, &mut app, "Apply Material", None);
    assert!(!app.state.can_undo() && app.state.can_redo());
    press(1280, &mut frame, &mut app, "Refresh", None);
    assert!(app.windows.picker.as_ref().unwrap().lit.is_none());
    fs::write(&file, &original).unwrap();
    press(1280, &mut frame, &mut app, "Refresh", None);
    text(&frame(&mut app, vec![], None).0, "Shared sphere");
    press(1280, &mut frame, &mut app, "Apply Material", None);
    assert_eq!(ground(&app.state).asset, super::BLUE);
    assert!(app.state.undo().unwrap() && !app.state.can_undo());
    assert_eq!(fs::read(file).unwrap(), original);
}

// 完整场景的候选图应等于真正应用绑定后的独立渲染，不能用预览球、旧帧或仅目标网格代替。
#[test]
#[ignore = "需要 GPU、只读 XGame 和 XGC_WINDOWS_OUTPUT"]
fn lit_scene_pair_matches_real_binding_and_lighting_at_three_sizes() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut state = EditorState::load(&root, false).unwrap();
        state.select(Some(GROUND));
        let before = state.world().world_data();
        let mut app = EditorApp::new(state, Default::default());
        app.field_query = "render.material".into();
        let mut frame = frames_at(w, h, Instant::now);
        let path = |tag: &str| out.join(format!("{tag}-{w}.png"));
        let read = |app: &EditorApp<'_>| {
            let ctx = &app.viewport.as_ref().unwrap().context;
            let pair = app
                .material_targets
                .as_ref()
                .unwrap()
                .scene
                .as_ref()
                .unwrap();
            pair.each_ref()
                .map(|(t, _)| ctx.read_texture_rgba8(t, t.width(), t.height()).unwrap())
        };
        let reference = |app: &EditorApp<'_>| {
            let ctx = &app.viewport.as_ref().unwrap().context;
            let t = &app
                .material_targets
                .as_ref()
                .unwrap()
                .scene
                .as_ref()
                .unwrap()[0]
                .0;
            let size = [t.width(), t.height()];
            let mut renderer = app.project_renderer(ctx);
            let view = xgc_render::SceneView {
                hidden: Some(app.tree.hidden()),
                ..xgc_render::SceneView::new(t, app.orbit.view(size))
            };
            renderer.render_view(ctx, app.state.world(), view).unwrap();
            ctx.read_texture_rgba8(t, size[0], size[1]).unwrap()
        };
        let diff = |a: &[u8], b: &[u8]| {
            assert_eq!(a.len(), b.len());
            a.chunks_exact(4)
                .zip(b.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count()
        };
        for label in ["Concrete.mat", "BlueGloss.mat", "Scene A/B"] {
            press(w, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        let screen = frame(&mut app, vec![], Some(&path("compare"))).0;
        text(&screen, "Current #12");
        text(&screen, "Preview #12");
        let [current, preview] = read(&app);
        eprintln!("{w} candidate changed {} pixels", diff(&current, &preview));
        assert!(diff(&current, &preview) > 100);
        assert_eq!(diff(&current, &reference(&app)), 0);
        let mut env = before.environment.clone();
        env.lights.clear();
        env.ambient = [0.8, 0.04, 0.02];
        app.state.world.set_environment(env);
        text(
            &frame(&mut app, vec![], Some(&path("stale"))).0,
            "Scene changed. Capture again.",
        );
        press(w, &mut frame, &mut app, "Capture Again", None);
        frame(&mut app, vec![], Some(&path("redlight")));
        let [warm, altered] = read(&app);
        assert_eq!(diff(&warm, &reference(&app)), 0);
        assert!(diff(&warm, &current) > 100 && diff(&altered, &preview) > 100);
        app.state.world.set_environment(before.environment.clone());
        press(w, &mut frame, &mut app, "Capture Again", None);
        press(w, &mut frame, &mut app, "Dock Right", None);
        press(w, &mut frame, &mut app, "Maximize", Some(&path("side")));
        press(
            w,
            &mut frame,
            &mut app,
            "Apply Material",
            Some(&path("full")),
        );
        assert_eq!(ground(&app.state).asset, super::BLUE);
        assert_eq!(diff(&preview, &reference(&app)), 0);
        app.state.undo().unwrap();
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.can_undo() && !app.state.is_dirty());
    }
}
#[test]
#[ignore = "真实 GPU，仅更改临时工程"]
fn lit_scene_capture_refuses_stale_asset_then_recovers() {
    let (tmp, ui) = fixture();
    let mut app = ui.app;
    let mut frame = frames_at(1280, 720, Instant::now);
    let file = tmp.0.join("Resources/BlueGloss.mat");
    let bytes = fs::read(&file).unwrap();
    let before = app.state.world().world_data();
    for label in ["Concrete.mat", "BlueGloss.mat", "Scene A/B"] {
        press(1280, &mut frame, &mut app, label, None);
    }
    let info = "Roughness 0.90   Entity override";
    text(&frame(&mut app, vec![], None).0, info);
    fs::write(&file, "broken").unwrap();
    press(1280, &mut frame, &mut app, "Capture Again", None);
    text(
        &frame(&mut app, vec![], None).0,
        "Material changed. Refresh the list.",
    );
    press(1280, &mut frame, &mut app, "Apply Material", None);
    assert_eq!(app.state.world().world_data(), before);
    fs::write(&file, &bytes).unwrap();
    press(1280, &mut frame, &mut app, "Refresh", None);
    frame(&mut app, vec![], None);
    text(&frame(&mut app, vec![], None).0, info);
    press(1280, &mut frame, &mut app, "Cancel", None);
    assert_eq!(app.state.world().world_data(), before);
    assert_eq!(fs::read(file).unwrap(), bytes);
    assert!(!app.state.is_dirty() && !app.state.can_undo());
}
