//! 从空目录进入收集关。只操作工程面板与实体，不补写模板文件。
use super::super::{gpu, EditorApp};
use super::{blank, click, egui, form, fs, load_project, EditorState, Scratch};

#[test]
fn collect_level_identifies_a_star_outside_the_play_area_before_saving_progress() {
    let tmp = Scratch::new();
    let root = tmp.0.join("目标越界");
    let mut ui = blank();
    form(&mut ui, &root);
    click(&mut ui, "Collect");
    click(&mut ui, "Create Project");
    let state = &mut ui.app.state;
    let star = state
        .entities()
        .into_iter()
        .find(|row| row.name == "Star.2")
        .unwrap()
        .id;
    state.set_entity_position(star, [0., 15., 0.]).unwrap();
    state.play(Default::default()).unwrap();
    let _ = state.advance_play(std::time::Duration::from_millis(60));
    let found = state.play_log.entries.iter().any(|(_, issue)| {
        issue.message.contains("Star.2") && issue.message.contains("2.7") && issue.line.is_some()
    });
    assert!(found, "Play 诊断应包含越界的目标名、范围和脚本行号");
    state.stop();
    assert_eq!(state.entity_position(star).unwrap(), [0., 15., 0.]);
}

#[test]
fn collect_level_labels_are_portable_without_system_fonts() {
    use xgc_render::{FontAtlas, GlyphCoverage};
    for ch in include_str!("../../project_manager/locales.ron").chars() {
        assert_eq!(
            FontAtlas::coverage(ch),
            GlyphCoverage::Bundled,
            "缺少 {ch:?}"
        );
    }
}

#[test]
#[ignore = "需要 GPU，在 XGC_COLLECT_OUTPUT 指定的空目录中创建三份独立关卡"]
fn collect_level_at_three_widths() {
    use gpu::{frames, press};
    let out = std::path::PathBuf::from(std::env::var_os("XGC_COLLECT_OUTPUT").unwrap());
    for width in [1280, 1440, 1920] {
        let root = out.join(format!("拾光 {width}"));
        fs::create_dir(&root).unwrap();
        let mut app = EditorApp::new(EditorState::demo(), Default::default());
        let mut frame = frames(width);
        press(width, &mut frame, &mut app, "Project", None);
        frame(&mut app, vec![], None);
        frame(
            &mut app,
            vec![egui::Event::Text(root.to_str().unwrap().into())],
            None,
        );
        press(width, &mut frame, &mut app, "Collect", None);
        press(
            width,
            &mut frame,
            &mut app,
            "Create Project",
            Some(&out.join(format!("create-{width}.png"))),
        );
        assert_eq!(app.state.current_scene(), Some("scenes/Main.json"));
        frame(&mut app, vec![], None);
        let (_, scene) = frame(&mut app, vec![], None);
        // 实际点击左上方星星的中心，不能选中背后的光芒或背景。
        let pos = scene.center()
            + egui::vec2(-2.8, -1.4) * (scene.height() / (14. * 30f32.to_radians().tan()));
        frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
        for pressed in [true, false] {
            frame(&mut app, vec![gpu::pointer(pos, pressed)], None);
        }
        let star = app
            .state
            .entities()
            .into_iter()
            .find(|row| row.name == "Star.1")
            .unwrap();
        assert_eq!(app.state.selected(), Some(star.id));
        press(
            width,
            &mut frame,
            &mut app,
            "Play",
            Some(&out.join(format!("edit-{width}.png"))),
        );
        assert!(app.state.is_playing());
        app.state
            .advance_play(std::time::Duration::from_millis(100))
            .unwrap();
        press(
            width,
            &mut frame,
            &mut app,
            "Stop",
            Some(&out.join(format!("play-{width}.png"))),
        );
        assert!(!app.state.is_playing() && !app.state.is_dirty());
    }
}

#[test]
fn collect_level_can_be_rearranged_saved_played_and_copied_from_an_empty_folder() {
    let tmp = Scratch::new();
    let root = tmp.0.join("我的第一关");
    fs::create_dir(&root).unwrap();
    let mut ui = blank();
    form(&mut ui, &root);
    click(&mut ui, "Collect");
    click(&mut ui, "Create Project");
    let state = &mut ui.app.state;
    let game_id = load_project(&root.join("project.xgc")).unwrap().game_id;
    assert!(!root.join("Plugins").exists());
    assert!(root.join("Scripts/Collect.lua").is_file());
    assert!(root.join("locales.ron").is_file());
    let rows = state.entities();
    let find = |name: &str| rows.iter().find(|r| r.name == name).unwrap().id;
    let player = find("Player");
    let start = state.entity_position(player).unwrap();
    // 作者把三颗星排成横线。只按 D 能否通关取决于编辑结果，不能由脚本写死路线。
    for (i, name) in ["Star.1", "Star.2", "Star.3"].iter().enumerate() {
        let x = start[0] + (i + 1) as f32 * 1.5;
        state
            .set_entity_position(find(name), [x, start[1], 0.])
            .unwrap();
    }
    click(&mut ui, "Save");
    let mut state = EditorState::open(&root).unwrap();
    let draft = state.world().world_data();
    let profile = xgc_store::UserData::at(&tmp.0, xgc_store::DataScope::Preview, &game_id);
    let slot = profile.root().unwrap().join("Saves/collect.sav");
    let play = |state: &mut EditorState, key: egui::Key, steps: usize| {
        state.play(Default::default()).unwrap();
        state
            .play
            .as_mut()
            .unwrap()
            .runner
            .set_user_data(profile.clone());
        let mut input = xgc_host::window::WindowInput::default();
        input.replay_key(key, true);
        for _ in 0..steps {
            state
                .advance_play_with_io(
                    std::time::Duration::from_millis(17),
                    Some(&mut input),
                    |_, _| {},
                )
                .unwrap();
        }
        let x = state.entity_position(player).unwrap()[0];
        state.stop();
        assert_eq!(state.world().world_data(), draft);
        x
    };
    let first = play(&mut state, egui::Key::D, 32);
    assert!(first > start[0] + 1. && first < start[0] + 2.5);
    let checkpoint = fs::read(&slot).unwrap();
    let finish = play(&mut state, egui::Key::D, 130);
    assert!(
        (finish - (start[0] + 4.5)).abs() < 0.6,
        "通关应停在最后一颗星附近，实际 {finish}"
    );
    assert_ne!(fs::read(&slot).unwrap(), checkpoint);
    assert!((play(&mut state, egui::Key::A, 12) - finish).abs() < 0.01);
    // 已经通关的作者挪动目标后再次预览，旧进度不能带着玩家直接获胜。
    state
        .set_entity_position(find("Star.1"), [0., 1., 0.])
        .unwrap();
    state.play(Default::default()).unwrap();
    state.play.as_mut().unwrap().runner.set_user_data(profile);
    state
        .advance_play(std::time::Duration::from_millis(100))
        .unwrap();
    assert_eq!(state.entity_position(find("Star.1")).unwrap(), [0., 1., 0.]);
    assert_eq!(
        state.entity_position(player).unwrap(),
        start,
        "改路线后应从新起点试玩"
    );
    state.stop();
    let copy = tmp.0.join("关卡副本");
    state.save_project_as(&copy).unwrap();
    assert_ne!(
        game_id,
        load_project(&copy.join("project.xgc")).unwrap().game_id
    );
    for file in ["Scripts/Collect.lua", "locales.ron", "input.ron"] {
        assert_eq!(
            fs::read(copy.join(file)).unwrap(),
            fs::read(root.join(file)).unwrap()
        );
    }
    assert!(!root.join("Saves").exists() && !copy.join("Saves").exists());
}
