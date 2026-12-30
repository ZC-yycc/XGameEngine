//! 用可控时间驱动生产工作区，区分每帧绘制次数、固定步和设备边沿。
use super::{
    egui,
    gpu::{frames_at, press},
    EditorApp, EditorState,
};
use super::{gpu::pointer, key, EntityId, World};
use std::fs;
use std::{
    cell::Cell,
    path::PathBuf,
    time::{Duration, Instant},
};
use xgc_world::{
    Camera, GlobalTransform, MeshRenderer, Script, Transform, UiElement, UiInteraction, UiLayout,
};

pub(super) fn pixels(app: &EditorApp<'_>) -> Vec<u8> {
    let pic = app.game.picture.as_ref().unwrap();
    let [w, h] = app.game.size;
    app.viewport
        .as_ref()
        .unwrap()
        .context
        .read_texture_rgba8(&pic.texture, w, h)
        .unwrap()
}

pub(super) fn button(anchor: [f32; 2]) -> (UiElement, UiLayout, UiInteraction) {
    (
        UiElement {
            kind: "button".into(),
            background: [0.05, 0.66, 0.23, 1.],
            text: "Test".into(),
            anchor_min: anchor,
            anchor_max: anchor,
            offset_min: [-30., -20.],
            offset_max: [30., 20.],
            ..Default::default()
        },
        UiLayout::default(),
        UiInteraction::default(),
    )
}

#[test]
#[ignore = "需要 GPU、XGC_PLAYER、XGC_WINDOWS_OUTPUT，独立播放器逐帧对照"]
fn game_window_matches_player_and_restores_edit_state() {
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let project = super::super::first_frame_tests::static_project();
    let tmp = crate::scratch::Scratch::new();
    let mut world = World::new();
    let camera = Transform {
        position: [0., 0., 5.],
        ..Default::default()
    };
    world.spawn((
        Camera::default(),
        camera,
        GlobalTransform::from_local(&camera),
    ));
    let object = world.spawn((
        Transform::default(),
        GlobalTransform::default(),
        MeshRenderer {
            model: "builtin://cube".into(),
        },
        Script {
            paths: vec!["Scripts/time.lua".into()],
        },
    ));
    let id = world.entity(object).unwrap();
    world.spawn(button([0.1, 0.1]));
    world.spawn(button([0.9, 0.9]));
    fs::create_dir_all(project.0.join("Scripts")).unwrap();
    fs::write(
        project.0.join("Scripts/time.lua"),
        r#"
        local n = 0
        function update(ctx)
            n = n + 1
            set_pos(ctx, n * 0.25, 0, 0)
        end
    "#,
    )
    .unwrap();
    xgc_store::save_world(&project.0.join("showcase.json"), &world.world_data()).unwrap();
    let input = tmp.0.join("input.txt");
    fs::write(&input, "frames 3\n").unwrap();
    let replay = tmp.0.join("player");
    let result = std::process::Command::new(std::env::var_os("XGC_PLAYER").unwrap())
        .arg(&project.0)
        .args(["3", "--replay"])
        .arg(input)
        .arg(&replay)
        .args(["--capture", "1,2,3"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let trace = fs::read_to_string(replay.join("trace.txt")).unwrap();
    let step = Duration::from_secs_f32(1. / 60.);
    for dual in [false, true] {
        let time = Cell::new(Instant::now());
        let mut frame = frames_at(1280, 720, || time.get());
        let mut app = EditorApp::new(
            EditorState::load(&project.0, false).unwrap(),
            Default::default(),
        );
        app.state.select(Some(id));
        let before = app.state.world().world_data();
        let orbit = app.orbit.view([800, 450]);
        if dual {
            for label in ["Window", "Game"] {
                press(1280, &mut frame, &mut app, label, None);
            }
        }
        press(1280, &mut frame, &mut app, "Play", None);
        assert!(app.game.focused);
        assert_eq!(app.game.scene_visible, dual);
        for n in 1..=3 {
            if n == 2 {
                press(1280, &mut frame, &mut app, "Pause", None);
                time.set(time.get() + Duration::from_secs(2));
                frame(&mut app, vec![], None);
                assert_eq!(app.state.play_log.step, 1);
                if dual {
                    for label in ["Fit", "1:1", "Safe Area"] {
                        press(1280, &mut frame, &mut app, label, None);
                    }
                }
                press(1280, &mut frame, &mut app, "Step", None);
            } else {
                if n == 3 {
                    press(1280, &mut frame, &mut app, "Resume", None);
                }
                time.set(time.get() + step);
            }
            let path = out.join(format!("play-{dual}-{n}.png"));
            frame(&mut app, vec![], Some(&path));
            assert_eq!(app.state.play_log.step, n);
            assert_eq!(
                app.state.entity_position(id),
                Some([n as f32 * 0.25, 0., 0.])
            );
            let hash = format!("{:016x}", app.state.world().state_hash());
            assert_eq!(
                Some(hash.as_str()),
                trace.lines().nth(n as usize).unwrap().split('\t').nth(4)
            );
            let png = fs::read(replay.join(format!("frame-{n}.png"))).unwrap();
            let expected = eframe::icon_data::from_png_bytes(&png).unwrap().rgba;
            let actual = pixels(&app);
            assert_eq!(actual.len(), expected.len());
            let diff = actual
                .chunks_exact(4)
                .zip(expected.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            eprintln!("dual={dual} step={n} hash={hash} pixel_diff={diff}");
            assert_eq!(diff, 0);
        }
        if dual {
            let (_, rect) = frame(&mut app, vec![], None);
            frame(
                &mut app,
                vec![
                    egui::Event::PointerMoved(rect.center()),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0., 60.),
                        modifiers: Default::default(),
                    },
                ],
                None,
            );
            assert_ne!(orbit, app.orbit.view([800, 450]));
            app.state.select(None);
        }
        press(1280, &mut frame, &mut app, "Stop", None);
        assert_eq!(app.state.world().world_data(), before);
        assert_eq!(app.state.selected(), Some(id));
        assert_eq!(app.orbit.view([800, 450]), orbit);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
    }
}

#[test]
#[ignore = "需要 GPU，在真实控件切换竖屏、缩放、焦点和停靠"]
fn game_window_hud_and_focus_follow_image() {
    let mut world = World::new();
    let anchors = [[0.04, 0.03], [0.5, 0.5], [0.96, 0.97]];
    let ids = anchors.map(|anchor| {
        let k = world.spawn(button(anchor));
        world.entity(k).unwrap()
    });
    let time = Cell::new(Instant::now());
    let step = Duration::from_secs_f32(1. / 60.);
    let mut frame = frames_at(1440, 900, || time.get());
    let mut app = EditorApp::new(EditorState::new(world), Default::default());
    for label in ["Window", "Game", "1280 × 720", "720 × 1280", "Play"] {
        press(1440, &mut frame, &mut app, label, None);
    }
    let image = app.game.image.unwrap();
    let texture = app.game.picture.as_ref().unwrap().handle;
    assert_eq!(app.game.size, [720, 1280]);
    let interaction = |app: &EditorApp, id: EntityId| {
        let world = app.state.world();
        *world.get::<UiInteraction>(world.key(id).unwrap()).unwrap()
    };
    for scale in [1., 0.5] {
        if scale < 1. {
            for label in ["Fit", "50%"] {
                press(1440, &mut frame, &mut app, label, None);
            }
        }
        let rect = app.game.image.unwrap();
        assert!((rect.width() - image.width() * scale).abs() < 0.01);
        assert_eq!(app.game.picture.as_ref().unwrap().handle, texture);
        for (anchor, id) in anchors.into_iter().zip(ids) {
            let p = rect.min + rect.size() * egui::vec2(anchor[0], anchor[1]);
            frame(&mut app, vec![egui::Event::PointerMoved(p)], None);
            time.set(time.get() + step);
            frame(&mut app, vec![pointer(p, true), pointer(p, false)], None);
            assert!(
                interaction(&app, id).clicked,
                "{anchor:?} {scale} focus={}",
                app.game.focused
            );
            time.set(time.get() + step);
            frame(&mut app, vec![], None);
            assert!(!interaction(&app, id).clicked);
        }
        let black = rect.left_center() - egui::vec2(5., 0.);
        time.set(time.get() + step);
        frame(
            &mut app,
            vec![
                egui::Event::PointerMoved(black),
                pointer(black, true),
                pointer(black, false),
            ],
            None,
        );
        assert!(!app.game.focused);
        assert!(ids.iter().all(|&id| !interaction(&app, id).clicked));
    }
    for label in ["Right", "Below", "Tabs", "Scene"] {
        press(1440, &mut frame, &mut app, label, None);
    }
    frame(&mut app, vec![], None);
    assert!(app.game.picture.is_none() && app.game.scene_visible);
    press(1440, &mut frame, &mut app, "Game", None);
    assert!(app.game.picture.is_some() && !app.game.scene_visible);
    frame(&mut app, vec![key(egui::Key::F11)], None);
    assert!(app.immersive);
}

#[test]
#[ignore = "需要 GPU，使用临时脚本验证编辑器搜索焦点"]
fn log_search_does_not_press_game_keys() {
    let tmp = crate::scratch::Scratch::new();
    std::fs::write(
        tmp.0.join("input.ron"),
        r#"InputMap(actions: {"Jump": [Key(KeyJ)]})"#,
    )
    .unwrap();
    std::fs::write(tmp.0.join("input.lua"), r#"
        function update(ctx)
            set_pos(ctx, action_down(ctx, 'Jump') and 1 or 0, action_pressed(ctx, 'Jump') and 1 or 0, action_released(ctx, 'Jump') and 1 or 0)
        end"#).unwrap();
    let mut world = World::new();
    let actor = world.spawn((
        Transform::default(),
        Script {
            paths: vec!["input.lua".into()],
        },
    ));
    let id = world.entity(actor).unwrap();
    let scene = tmp.0.join("scene.json");
    xgc_store::save_world(&scene, &world.world_data()).unwrap();
    let clock = Cell::new(Instant::now());
    let mut frame = frames_at(1280, 720, || clock.get());
    let mut app = EditorApp::new(EditorState::open(&scene).unwrap(), Default::default());
    for label in ["Play", "Play Log", "Search logs"] {
        press(1280, &mut frame, &mut app, label, None);
    }
    clock.set(clock.get() + Duration::from_millis(17));
    let (screen, _) = frame(
        &mut app,
        vec![
            egui::Event::Key {
                key: egui::Key::J,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::Text("j".into()),
        ],
        None,
    );
    super::text(&screen, "j");
    assert_eq!(
        app.state.entity_position(id),
        Some([0.; 3]),
        "搜索输入泄漏给了脚本"
    );
    let center = app.game.image.unwrap().center();
    frame(&mut app, vec![egui::Event::PointerMoved(center)], None);
    clock.set(clock.get() + Duration::from_millis(17));
    frame(
        &mut app,
        vec![pointer(center, true), pointer(center, false)],
        None,
    );
    assert!(app.game.focused);
    assert_eq!(
        app.state.entity_position(id),
        Some([0.; 3]),
        "返回时沿用了搜索框里按住的键"
    );
    let mut up = key(egui::Key::J);
    if let egui::Event::Key { pressed, .. } = &mut up {
        *pressed = false;
    }
    frame(&mut app, vec![up], None);
    clock.set(clock.get() + Duration::from_millis(17));
    frame(&mut app, vec![key(egui::Key::J)], None);
    assert_eq!(app.state.entity_position(id), Some([1., 1., 0.]));
    press(1280, &mut frame, &mut app, "j", None);
    for released in [1., 0.] {
        clock.set(clock.get() + Duration::from_millis(17));
        frame(&mut app, vec![], None);
        assert_eq!(app.state.entity_position(id), Some([0., 0., released]));
    }
}

#[test]
#[ignore = "需要 GPU，检查错误恢复、分隔线和关闭重开"]
fn game_window_retry_and_reopen_keep_draft_and_camera() {
    let tmp = crate::scratch::Scratch::new();
    let path = tmp.0.join("local.json");
    let input = tmp.0.join("input.ron");
    let mut world = World::new();
    let key = world.spawn((Transform::default(),));
    let id = world.entity(key).unwrap();
    world.spawn(button([0.5, 0.5]));
    xgc_store::save_world(&path, &world.world_data()).unwrap();
    let disk = fs::read(&path).unwrap();
    let mut app = EditorApp::new(EditorState::open(&path).unwrap(), Default::default());
    app.state.select(Some(id));
    app.state.checkpoint();
    app.state.set_entity_position(id, [2., 1., 3.]).unwrap();
    let before = app.state.world().world_data();
    let camera = app.orbit.view([1280, 720]);
    fs::write(&input, "bad input").unwrap();
    let mut frame = frames_at(1280, 720, Instant::now);
    for label in ["Window", "Game"] {
        press(1280, &mut frame, &mut app, label, None);
    }
    let (screen, _) = frame(&mut app, vec![], None);
    super::text(&screen, "Cannot load Game text or input");
    fs::write(input, "InputMap(actions: {})").unwrap();
    press(1280, &mut frame, &mut app, "Retry", None);
    let (_, scene) = frame(&mut app, vec![], None);
    let old = app.game.picture.as_ref().unwrap().handle;
    let game = pixels(&app);
    assert!(game.chunks_exact(4).any(|p| p[1] > 150));
    let handle = scene.center_bottom() + egui::vec2(0., 3.);
    let end = handle - egui::vec2(0., 50.);
    frame(
        &mut app,
        vec![egui::Event::PointerMoved(handle), pointer(handle, true)],
        None,
    );
    frame(&mut app, vec![egui::Event::PointerMoved(end)], None);
    let (screen, after) = frame(&mut app, vec![pointer(end, false)], None);
    assert!(after.height() < scene.height() - 40.);
    assert_eq!(app.game.picture.as_ref().unwrap().handle, old);
    let close = super::text(&screen, "Tabs") + egui::vec2(38., 0.);
    frame(
        &mut app,
        vec![egui::Event::PointerMoved(close), pointer(close, true)],
        None,
    );
    frame(&mut app, vec![pointer(close, false)], None);
    frame(&mut app, vec![], None);
    assert!(app.game.picture.is_none());
    for label in ["Window", "Game"] {
        press(1280, &mut frame, &mut app, label, None);
    }
    frame(&mut app, vec![], None);
    assert_ne!(app.game.picture.as_ref().unwrap().handle, old);
    assert!(game == pixels(&app));
    assert_eq!(camera, app.orbit.view([1280, 720]));
    assert_eq!(before, app.state.world().world_data());
    assert!(app.state.is_dirty() && app.state.can_undo());
    assert_eq!(app.state.selected(), Some(id));
    assert_eq!(fs::read(path).unwrap(), disk);
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT，记录含设备等待的编辑器整帧耗时"]
fn game_view_cost() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let mut frame = frames_at(1440, 900, Instant::now);
    let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
    for mode in ["Scene", "Both"] {
        if mode == "Both" {
            for label in ["Window", "Game"] {
                press(1440, &mut frame, &mut app, label, None);
            }
        }
        let mut times = vec![];
        for n in 0..25 {
            let start = Instant::now();
            frame(&mut app, vec![], None);
            app.viewport
                .as_ref()
                .unwrap()
                .context
                .device()
                .poll(eframe::wgpu::Maintain::Wait);
            if n >= 4 {
                times.push(start.elapsed());
            }
        }
        times.sort();
        eprintln!("{mode} median={:?} p95={:?}", times[10], times[19]);
    }
}
