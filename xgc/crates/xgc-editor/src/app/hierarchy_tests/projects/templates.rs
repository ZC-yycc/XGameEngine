//! 模板卡、创建和试玩必须指向同一份关卡。预览期间不能动用作者入口。
use super::*;

fn play_key(ui: &mut HierarchyUi<'_>, held: bool) {
    let modifiers = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    // egui 根据前一帧的按下集合重算 repeat。长按期间不能在两次事件之间松键。
    for repeat in [false, true].into_iter().take(if held { 2 } else { 1 }) {
        ui.input(egui::RawInput {
            modifiers,
            events: vec![egui::Event::Key {
                key: egui::Key::P,
                physical_key: None,
                pressed: true,
                repeat,
                modifiers,
            }],
            ..Default::default()
        });
        if held {
            assert!(ui.app.state.is_playing(), "按住 Ctrl+P 时只启动一次");
        }
    }
    ui.frame(vec![egui::Event::Key {
        key: egui::Key::P,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
}

#[test]
fn template_shows_controls_files_and_dependencies_before_writing() {
    let tmp = Scratch::new();
    let root = tmp.0.join("夜航");
    let mut ui = blank();
    let before = ui.app.state.world().world_data();
    form(&mut ui, &root);
    click(&mut ui, "Collect");
    let screen = ui.frame(vec![]);
    for label in [
        "Scripts/Collect.lua",
        "locales.ron",
        "WASD move   R return   E replay after win",
        "No native plugins",
        "Edit controls in input.ron.",
    ] {
        text(&screen, label);
    }
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!root.exists());
    click(&mut ui, "Sample");
    let screen = ui.frame(vec![]);
    assert!(visible_text(&screen, "Scripts/Collect.lua").is_none());
    text(&screen, "No scripts");
    assert!(!root.exists());
}

#[test]
fn play_shortcut_respects_text_focus_repeat_pause_and_stop() {
    let tmp = Scratch::new();
    let root = tmp.0.join("夜航");
    let mut ui = blank();
    form(&mut ui, &root);
    play_key(&mut ui, false);
    assert!(!ui.app.state.is_playing());
    click(&mut ui, "Collect");
    click(&mut ui, "Create Project");
    let scene = root.join("scenes/Main.json");
    let original = fs::read(&scene).unwrap();
    let world = ui.app.state.world().world_data();
    play_key(&mut ui, true);
    assert!(ui.app.state.is_playing());
    click(&mut ui, "Pause");
    assert!(ui.app.state.is_paused());
    play_key(&mut ui, false);
    assert!(!ui.app.state.is_playing());
    assert_eq!(ui.app.state.world().world_data(), world);
    assert!(original == fs::read(scene).unwrap());
}

#[test]
#[ignore = "需要 GPU，逐像素核对模板与创建后 Game 的启动画面"]
fn template_first_frames_at_three_sizes() {
    use super::super::gpu::{frames_at, press};
    use crate::app::EditorApp;
    use std::path::PathBuf;
    let output = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let source = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let tmp = Scratch::new();
        let mut app = EditorApp::new(
            EditorState::load(&source, false).unwrap(),
            Default::default(),
        );
        app.remember_project(None);
        let mut frame = frames_at(width, height, std::time::Instant::now);
        for label in ["Collect", "Sample", "Empty"] {
            let target = tmp.0.join(format!("模板 {label}"));
            press(width, &mut frame, &mut app, "Project", None);
            frame(&mut app, vec![], None);
            frame(
                &mut app,
                vec![egui::Event::Text(target.to_string_lossy().into_owned())],
                None,
            );
            press(width, &mut frame, &mut app, label, None);
            frame(&mut app, vec![], None);
            let snapshot = app.template_pixels().expect("卡片缺少实际渲染");
            assert!(!target.exists());
            if label == "Collect" {
                for (action, shot) in [
                    ("Dock Right", "card"),
                    ("Maximize", "side"),
                    ("Restore", "max"),
                    ("Dock Bottom", "return"),
                ] {
                    press(
                        width,
                        &mut frame,
                        &mut app,
                        action,
                        Some(&output.join(format!("template-{shot}-{width}.png"))),
                    );
                    assert!(app.template_pixels().unwrap() == snapshot);
                }
            }
            press(
                width,
                &mut frame,
                &mut app,
                "Create Project",
                Some(&output.join(format!("template-{label}-{width}.png"))),
            );
            assert_eq!(app.state.current_scene(), Some("scenes/Main.json"));
            assert!(target.join("scenes/Main.json").is_file());
            let manifest = load_project(&target.join("project.xgc")).unwrap();
            assert!(manifest.native_plugins.is_empty());
            assert!(target.join("input.ron").is_file());
            assert_eq!(
                target.join("Scripts/Collect.lua").is_file(),
                label == "Collect"
            );
            assert_eq!(target.join("locales.ron").is_file(), label == "Collect");
            let view = app.viewport.as_ref().unwrap();
            let gpu = &view.context;
            let [w, h] = [320, 180];
            let texture = gpu
                .device()
                .create_texture(&eframe::wgpu::TextureDescriptor {
                    label: Some("new-project-game"),
                    size: eframe::wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: eframe::wgpu::TextureDimension::D2,
                    format: eframe::wgpu::TextureFormat::Rgba8UnormSrgb,
                    usage: eframe::wgpu::TextureUsages::RENDER_ATTACHMENT
                        | eframe::wgpu::TextureUsages::TEXTURE_BINDING
                        | eframe::wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                });
            let mut renderer = app.project_renderer(gpu);
            let game_text =
                crate::app::hud::load_text(&app.state, xgc_host::Language::English).unwrap();
            renderer
                .render_game(gpu, &texture, app.state.world(), &game_text)
                .unwrap();
            let reference = gpu.read_texture_rgba8(&texture, w, h).unwrap();
            assert_eq!(snapshot.len(), reference.len());
            if label != "Empty" {
                assert!(reference.chunks_exact(4).any(|p| p != &reference[0..4]));
            }
            let delta = reference
                .iter()
                .zip(&snapshot)
                .filter(|(a, b)| a != b)
                .count();
            println!("{width} {label} changed_bytes={delta}");
            assert_eq!(delta, 0);
            if label == "Collect" {
                frame(&mut app, vec![], None);
                let screen = frame(
                    &mut app,
                    vec![],
                    Some(&output.join(format!("template-created-{width}.png"))),
                )
                .0;
                text(&screen, "Main");
                text(&screen, "Play");
                assert!(app
                    .status
                    .as_ref()
                    .is_some_and(|s| s.contains("Ctrl+P") && s.contains("scenes/Main.json")));
            }
        }
    }
}
