//! 验收实际运行副本的预载、取消、激活与停止。
use super::{
    gpu::{frames_at, press},
    text, EditorApp, EditorState,
};
use std::{path::PathBuf, time::Instant};

#[test]
#[ignore = "需 GPU、XGC_SAVE_PROJECT 同级 Dawnline 与 XGC_WINDOWS_OUTPUT"]
fn loading_scene_dawnline_between_steps() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let path = root.parent().unwrap().join("Dawnline");
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        let now = Instant::now();
        let mut frame = frames_at(width, height, || now);
        let mut app = EditorApp::new(EditorState::load(&path, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let pick = app.state.selected();
        macro_rules! clicks {
            ($($key:expr),*)=>{$(press(width,&mut frame,&mut app,$key,None);)*}
        }
        clicks!("Play", "Pause", "Window", "Scene Loading", "Prepare");
        let (screen, _) = frame(&mut app, vec![], Some(&shot("request")));
        text(&screen, "Requested");
        clicks!("Step", "Cancel Load");
        let (screen, _) = frame(&mut app, vec![], Some(&shot("cancelled")));
        text(&screen, "Cancelled");
        assert_eq!(app.state.play_scene_generation(), Some(0));
        // 模拟读取时才发现丢失的模型。重试重新读取同一份干净工程。
        let project = app.state.project.clone().unwrap();
        let runner = &mut app.state.play.as_mut().unwrap().runner;
        let catalog = runner.scene_catalog().unwrap().clone();
        let current = runner.current_scene().unwrap().to_string();
        let broken = std::cell::Cell::new(true);
        runner.set_scene_source(
            catalog,
            current,
            project.manifest().next_entity_id,
            move |file| {
                if broken.replace(false) {
                    let mut world = xgc_world::World::new();
                    world.spawn((xgc_world::MeshRenderer {
                        model: "unavailable.glb".into(),
                    },));
                    return Ok(world.world_data());
                }
                project.load_scene(&file.world).map_err(|e| e.to_string())
            },
        );
        clicks!("Prepare", "Step", "Step");
        let (screen, _) = frame(&mut app, vec![], Some(&shot("failed")));
        text(&screen, "Failed");
        assert_eq!(app.state.play_scene_generation(), Some(0));
        let status = |app: &EditorApp<'_>| {
            app.state
                .play
                .as_ref()
                .unwrap()
                .runner
                .scene_loads()
                .next()
                .unwrap()
                .clone()
        };
        assert!(status(&app).asset.unwrap().contains("unavailable.glb"));
        clicks!("Retry Load", "Step", "Step", "Dock Right");
        let (screen, _) = frame(&mut app, vec![], Some(&shot("checking")));
        text(&screen, "Preparing");
        assert_eq!(status(&app).checked, 1);
        clicks!("Close", "Window", "Scene Loading");
        let count = status(&app).total;
        assert!((2..45).contains(&count));
        for _ in 1..count {
            clicks!("Step");
        }
        let (screen, _) = frame(&mut app, vec![], Some(&shot("ready")));
        eprintln!("{width} {:?}", status(&app));
        text(&screen, "Ready");
        assert_eq!(app.state.play_scene_generation(), Some(0));
        clicks!("Maximize");
        frame(&mut app, vec![], None);
        frame(&mut app, vec![], Some(&shot("load-max")));
        clicks!("Restore", "Activate");
        let (screen, _) = frame(&mut app, vec![], Some(&shot("activating")));
        text(&screen, "Activating");
        assert_eq!(app.state.play_scene_generation(), Some(0));
        clicks!("Step");
        assert_eq!(app.state.play_scene_generation(), Some(1));
        assert_eq!(app.state.selected(), None);
        assert_eq!(
            &*app
                .state
                .play
                .as_ref()
                .unwrap()
                .runner
                .current_scene()
                .unwrap(),
            "scenes/Summit.json"
        );
        clicks!("Step");
        let (screen, _) = frame(&mut app, vec![], Some(&shot("summit")));
        text(&screen, "Active");
        clicks!("Model Cache");
        let (cache, _) = frame(&mut app, vec![], Some(&shot("summit-cache")));
        text(&cache, "Viewport models");
        assert_eq!(app.viewport.as_ref().unwrap().renderer.meshes().len(), 8);
        clicks!("Scene Requests");
        let selected = |screen: &super::egui::FullOutput, name: &str| {
            let pos = text(screen, name);
            screen.shapes.iter().any(|item|matches!(&item.shape,super::egui::Shape::Rect(r) if r.fill==super::super::theme::ACTIVE && r.rect.contains(pos)))
        };
        assert!(selected(&screen, "Summit"), "顶部必须随运行副本切关");
        assert!(!selected(&screen, "Ridge"));
        assert_eq!(app.state.current_scene(), Some("scenes/Ridge.json"));
        clicks!("Ridge");
        assert_eq!(app.state.play_scene_generation(), Some(1));
        assert_eq!(app.state.diagnostic_scene(), "scenes/Summit.json");
        clicks!("Stop");
        let (stopped, _) = frame(&mut app, vec![], Some(&shot("stopped")));
        assert!(selected(&stopped, "Ridge"));
        assert_eq!(app.state.play_scene_generation(), None);
        assert_eq!(app.state.selected(), pick);
        assert_eq!(app.state.world().world_data(), before);
    }
}

#[test]
#[ignore = "需显卡、只读 Dawnline 与项目外截图目录"]
fn loading_cache_drops_old_scene_even_when_maximized() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let path = root.parent().unwrap().join("Dawnline");
    let now = Instant::now();
    let mut frame = frames_at(1280, 720, || now);
    let mut app = EditorApp::new(EditorState::load(&path, false).unwrap(), Default::default());
    for label in ["Play", "Pause", "Window", "Scene Loading"] {
        press(1280, &mut frame, &mut app, label, None);
    }
    let runner = &mut app.state.play.as_mut().unwrap().runner;
    let catalog = runner.scene_catalog().unwrap().clone();
    let name = runner.current_scene().unwrap().to_string();
    runner.set_scene_source(catalog, name, 320, |_| {
        Ok(xgc_world::World::new().world_data())
    });
    let count = |app: &EditorApp<'_>| {
        let renderer = &app.viewport.as_ref().unwrap().renderer;
        (renderer.meshes().len(), renderer.gpu_mesh_count())
    };
    let (cpu, gpu) = count(&app);
    assert!(cpu > 0 && gpu > 0);
    for label in ["Prepare", "Step", "Activate", "Maximize", "Step", "Restore"] {
        press(1280, &mut frame, &mut app, label, None);
    }
    frame(&mut app, vec![], None);
    assert_eq!(app.state.play_scene_generation(), Some(1));
    assert_eq!(app.state.world().len(), 0);
    assert_eq!(count(&app), (0, 0), "空场景仍带有旧关卡的模型");
}

#[test]
#[ignore = "需 GPU、只读 Dawnline 的 Fir.glb 与项目外截图目录"]
fn loading_cache_prefetch_failure_and_retry_at_three_widths() {
    use xgc_render::ModelState;
    use xgc_world::{Camera, GlobalTransform, LodGroup, LodLevel, Transform, World};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let source = root.parent().unwrap().join("Dawnline/Resources/Fir.glb");
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("{name}-{w}.png"));
        let tmp = super::super::first_frame_tests::static_project();
        let mut world = World::new();
        world.spawn((
            Camera::default(),
            Transform::default(),
            GlobalTransform::default(),
        ));
        // 可见的内建立方体必须全程保留。越过显示距离的模型走后台管线。
        let visible = Transform {
            position: [0., 0., -3.],
            ..Default::default()
        };
        world.spawn((
            visible,
            GlobalTransform::from_local(&visible),
            xgc_world::MeshRenderer {
                model: "builtin://cube".into(),
            },
        ));
        let local = Transform {
            position: [0., 0., -28.],
            ..Default::default()
        };
        world.spawn((
            local,
            GlobalTransform::from_local(&local),
            LodGroup {
                levels: vec![LodLevel {
                    model: "Grove.glb".into(),
                    max_distance: 3.,
                }],
            },
        ));
        xgc_store::save_world(&tmp.0.join("showcase.json"), &world.world_data()).unwrap();
        let file = tmp.0.join("Grove.glb");
        std::fs::write(&file, "broken").unwrap();
        let mut app = EditorApp::new(
            EditorState::load(&tmp.0, false).unwrap(),
            Default::default(),
        );
        let before = app.state.world().world_data();
        let now = Instant::now();
        let mut frame = frames_at(w, h, || now);
        let row = |app: &EditorApp<'_>| {
            app.viewport
                .as_ref()
                .unwrap()
                .renderer
                .model_states()
                .find_map(|(name, state)| (name == "Grove.glb").then_some(state))
        };
        for label in ["Play", "Pause", "Window", "Scene Loading", "Model Cache"] {
            press(w, &mut frame, &mut app, label, None);
        }
        let (screen, _) = frame(&mut app, vec![], Some(&shot("failed")));
        assert_eq!(row(&app), Some(ModelState::Failed));
        text(&screen, "Failed");
        text(&screen, "Grove.glb");
        std::fs::copy(&source, &file).unwrap();
        press(w, &mut frame, &mut app, "Retry Prefetch", None);
        for _ in 0..100 {
            frame(&mut app, vec![], None);
            if matches!(row(&app), Some(ModelState::Resident { .. })) {
                break;
            }
        }
        let Some(ModelState::Resident {
            bytes, rigid: true, ..
        }) = row(&app)
        else {
            panic!("重试没有交付模型 {:?}", row(&app));
        };
        eprintln!("{w} prefetched {bytes} bytes");
        assert!(bytes > 0);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("recovered")));
        text(&screen, "0 in cooldown");
        press(w, &mut frame, &mut app, "Dock Right", None);
        press(w, &mut frame, &mut app, "Filter model path or GUID", None);
        frame(
            &mut app,
            vec![super::egui::Event::Text("Nothing".into())],
            None,
        );
        let (screen, _) = frame(&mut app, vec![], Some(&shot("filter")));
        text(&screen, "No matching models");
        press(w, &mut frame, &mut app, "Clear Filter", None);
        press(w, &mut frame, &mut app, "Filter model path or GUID", None);
        frame(
            &mut app,
            vec![super::egui::Event::Text("gRoVe".into())],
            None,
        );
        let (screen, _) = frame(&mut app, vec![], Some(&shot("cache-right")));
        text(&screen, "Grove.glb");
        assert!(super::visible_text(&screen, "builtin://cube").is_none());
        let pos = text(&screen, "Copy");
        frame(
            &mut app,
            vec![
                super::egui::Event::PointerMoved(pos),
                super::gpu::pointer(pos, true),
            ],
            None,
        );
        let (copy, _) = frame(&mut app, vec![super::gpu::pointer(pos, false)], None);
        assert_eq!(copy.platform_output.copied_text, "Grove.glb");
        press(w, &mut frame, &mut app, "Clear Filter", None);
        press(w, &mut frame, &mut app, "Maximize", None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("cache-max")));
        text(&screen, "Drawing suspended");
        for label in [
            "Restore",
            "Close",
            "Window",
            "Scene Loading",
            "Scene Requests",
            "Stop",
        ] {
            press(w, &mut frame, &mut app, label, None);
        }
        assert_eq!(app.state.world().world_data(), before);
    }
}
