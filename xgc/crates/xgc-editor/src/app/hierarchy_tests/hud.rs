//! 通过工作区的检查器、视口工具栏与画布操作 HUD，不创建 Play 会话。
use super::{egui, key, text, unsaved::click, visible_text, EntityId, HierarchyUi, World};
use xgc_world::{Parent, UiElement, UiLayout};

fn sample(s: &str, width: f32) -> (HierarchyUi<'static>, EntityId) {
    let mut world = World::new();
    let panel = world.spawn((
        UiElement {
            offset_min: [80., 100.],
            offset_max: [560., 300.],
            clip_children: true,
            ..Default::default()
        },
        UiLayout::default(),
    ));
    let parent = world.entity(panel).unwrap();
    let child = world.spawn((
        UiElement {
            kind: "text".into(),
            text: s.into(),
            text_size: 20.,
            offset_min: [12., 24.],
            offset_max: [12. + width, 60.],
            ..Default::default()
        },
        UiLayout::default(),
        Parent { entity: parent },
    ));
    let id = world.entity(child).unwrap();
    let mut ui = HierarchyUi::new(world, 1280);
    ui.app.state.select(Some(id));
    (ui, id)
}

#[test]
fn english_editor_preserves_multilingual_content() {
    let (mut ui, _) = sample("中文 日本語 한국어 Русский", 320.);
    let before = ui.app.state.world().world_data();
    let screen = ui.frame(vec![]);
    for name in ["Project", "Preferences", "Add Component", "HUD Canvas"] {
        text(&screen, name);
    }
    click(&mut ui, "Preferences");
    let panel = ui.frame(vec![]);
    text(&panel, "Language");
    click(&mut ui, "English");
    let options = ui.frame(vec![]);
    for lang in xgc_host::Language::ALL
        .into_iter()
        .filter(|v| *v != xgc_host::Language::English)
    {
        assert!(visible_text(&options, lang.native_name()).is_none());
    }
    ui.frame(vec![key(egui::Key::Escape)]);
    assert!(ui.app.prompt.is_none());
    click(&mut ui, "Close");
    click(&mut ui, "HUD Canvas");
    let screen = ui.frame(vec![]);
    for name in ["Back to Scene", "Anchors", "中文 日本語 한국어 Русский"] {
        text(&screen, name);
    }
    for shape in &screen.shapes {
        if let egui::Shape::Text(t) = &shape.shape {
            let s = t.galley.text();
            if s != "中文 日本語 한국어 Русский" {
                assert!(
                    !s.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)),
                    "{s}"
                );
            }
        }
    }
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn plain_text_has_no_game_language_picker_and_layout_preview_does_not_edit() {
    let (mut ui, id) = sample("Title", 300.);
    let original = ui.app.state.world().world_data();
    click(&mut ui, "HUD Canvas");
    let screen = ui.frame(vec![]);
    for label in [
        "Back to Scene",
        "1280 × 720",
        "Anchors",
        "Min offset",
        "Max offset",
        "Title",
    ] {
        text(&screen, label);
    }
    assert!(visible_text(&screen, "Game text  en").is_none());
    assert_eq!(
        screen
            .shapes
            .iter()
            .filter(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Title"))
            .count(),
        1,
        "静态文本只显示一次"
    );
    click(&mut ui, "1280 × 720");
    click(&mut ui, "720 × 1280");
    text(&ui.frame(vec![]), "720 × 1280");
    ui.frame(vec![key(egui::Key::Escape)]);
    text(&ui.frame(vec![]), "HUD Canvas");
    assert_eq!(ui.app.state.selected(), Some(id));
    assert_eq!(ui.app.state.world().world_data(), original);
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_playing());
}

#[test]
fn flags_missing_translations_and_overflow_including_parent_clip() {
    for (s, width, label) in [
        ("loc://absent", 200., "Invalid text key"),
        ("Long title", 24., "Overflow"),
        ("Title", 500., "Clipped by parent"),
    ] {
        let (mut ui, _) = sample(s, width);
        click(&mut ui, "HUD Canvas");
        text(&ui.frame(vec![]), label);
        assert!(!ui.app.state.is_dirty());
    }
}

#[test]
fn missing_layout_needs_an_explicit_addition() {
    let mut world = World::new();
    let key = world.spawn((UiElement::default(),));
    let id = world.entity(key);
    let mut ui = HierarchyUi::new(world, 1280);
    ui.app.state.select(id);
    let original = ui.app.state.world().world_data();
    let screen = ui.frame(vec![]);
    assert!(visible_text(&screen, "HUD Canvas").is_none());
    click(&mut ui, "Add Layout");
    text(&ui.frame(vec![]), "HUD Canvas");
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ui.app.state.world().world_data(), original);
}

fn layout(world: &World, id: EntityId) -> [f32; 4] {
    let mut tree = xgc_world::UiLayoutTree::default();
    tree.resolve(world, [1280., 720.]);
    tree.get(id).unwrap().rect
}

fn pixels(app: &super::EditorApp<'_>) -> Vec<u8> {
    let view = app.viewport.as_ref().unwrap();
    view.context
        .read_texture_rgba8(&view.texture, view.size[0], view.size[1])
        .unwrap()
}

// 用单独的渲染器和重新读入的词条/输入表作参照，检查手柄没有画进游戏纹理。
fn verify_render(app: &super::EditorApp<'_>, lang: xgc_host::Language) -> Vec<u8> {
    use super::wgpu;
    let view = app.viewport.as_ref().unwrap();
    let ctx = &view.context;
    let [width, height] = view.size;
    let target = ctx.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("hud-reference"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let input = xgc_host::project_input_map(app.state.project.as_ref().unwrap())
        .unwrap()
        .unwrap();
    let game_text = xgc_asset::localization::GameText {
        catalog: xgc_asset::localization::TextCatalog::load(&app.state.asset_paths()).unwrap(),
        bindings: xgc_host::binding_labels(&input),
        language: lang,
    };
    let mut game = app.project_renderer(ctx);
    game.render_game(ctx, &target, app.state.world(), &game_text)
        .unwrap();
    let reference = ctx.read_texture_rgba8(&target, width, height).unwrap();
    let rendered = pixels(app);
    assert_eq!(
        rendered
            .iter()
            .zip(&reference)
            .filter(|(a, b)| a != b)
            .count(),
        0,
        "{lang:?} 画布与游戏不一致"
    );
    rendered
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_HUD_OUTPUT。仅操作内存草稿"]
fn hud_canvas_at_three_widths() {
    use super::{
        gpu::{frames, pointer, press},
        EditorApp, EditorState,
    };
    use egui::{pos2, vec2, Event::PointerMoved};
    use std::path::PathBuf;
    use xgc_host::{window::fit_viewport, Language};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let dir = PathBuf::from(std::env::var_os("XGC_HUD_OUTPUT").unwrap());
    for width in [1280, 1440, 1920] {
        let shot = |name: &str| dir.join(format!("{name}-{width}.png"));
        let mut frame = frames(width);
        let mut state = EditorState::load(&root, false).unwrap();
        let id = EntityId::from_raw(27);
        state.select(Some(id));
        let before = state.world().world_data();
        let mut app = EditorApp::new(state, Default::default());
        press(
            width,
            &mut frame,
            &mut app,
            "HUD Canvas",
            Some(&shot("open")),
        );
        let (_, area) = frame(&mut app, vec![], None);
        let image = fit_viewport(area, [1280, 720]).unwrap();
        let scale = image.width() / 1280.;
        let at = |x: f32, y: f32| image.min + vec2(x, y) * scale;
        let mut last = None;
        for lang in Language::ALL {
            press(width, &mut frame, &mut app, lang.code(), None);
            let (screen, next) = frame(&mut app, vec![], Some(&shot(lang.code())));
            assert_eq!(next, area);
            text(&screen, &format!("Game text  {}", lang.code()));
            for warning in [
                "Overflow",
                "Missing glyph",
                "Invalid text key",
                "Outside canvas",
                "Clipped by parent",
            ] {
                assert!(
                    visible_text(&screen, warning).is_none(),
                    "{lang:?} {warning}"
                );
            }
            let actual = verify_render(&app, lang);
            if let Some(previous) = last {
                assert!(actual != previous);
            }
            last = Some(actual);
        }
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.can_undo() && !app.state.is_playing());
        let start = at(194., 49.);
        let dest = at(222., 57.);
        frame(
            &mut app,
            vec![PointerMoved(start), pointer(start, true)],
            None,
        );
        frame(&mut app, vec![PointerMoved(at(212., 53.))], None);
        frame(&mut app, vec![PointerMoved(dest)], Some(&shot("drag")));
        assert!(app.hud.as_ref().unwrap().dragging());
        assert_eq!(app.state.world().world_data(), before);
        assert_eq!(
            layout(app.hud.as_ref().unwrap().world(&app.state), id),
            [68., 42., 308., 30.]
        );
        frame(&mut app, vec![pointer(dest, false)], None);
        assert_eq!(layout(app.state.world(), id), [68., 42., 308., 30.]);
        assert!(app.state.undo().unwrap());
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.can_undo());
        let edge = at(348., 49.);
        let narrow = at(132., 49.);
        frame(
            &mut app,
            vec![PointerMoved(edge), pointer(edge, true)],
            None,
        );
        frame(&mut app, vec![PointerMoved(narrow)], None);
        frame(&mut app, vec![pointer(narrow, false)], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("overflow")));
        text(&screen, "Overflow");
        assert_eq!(layout(app.state.world(), id), [40., 34., 92., 30.]);
        assert!(app.state.undo().unwrap());
        assert_eq!(app.state.world().world_data(), before);
        press(width, &mut frame, &mut app, "Anchors", None);
        let origin = at(24., 24.);
        let center = at(194., 112.);
        frame(
            &mut app,
            vec![PointerMoved(origin), pointer(origin, true)],
            None,
        );
        frame(&mut app, vec![PointerMoved(center)], None);
        frame(&mut app, vec![pointer(center, false)], None);
        frame(&mut app, vec![], Some(&shot("anchored")));
        let world = app.state.world();
        let e = world.get::<UiElement>(world.key(id).unwrap()).unwrap();
        assert_eq!((e.anchor_min, e.anchor_max), ([0.5; 2], [0.5; 2]));
        assert_eq!(layout(world, id), [40., 34., 308., 30.]);
        assert!(app.state.undo().unwrap());
        assert!(!app.state.can_undo() && app.state.can_redo());
        frame(
            &mut app,
            vec![PointerMoved(start), pointer(start, true)],
            None,
        );
        frame(&mut app, vec![PointerMoved(dest)], None);
        assert!(app.hud.as_ref().unwrap().dragging());
        frame(&mut app, vec![key(egui::Key::Escape)], None);
        frame(&mut app, vec![pointer(dest, false)], None);
        assert!(app.state.can_redo() && !app.state.is_dirty());
        let hint = at(105., 85.);
        frame(
            &mut app,
            vec![PointerMoved(hint), pointer(hint, true)],
            None,
        );
        frame(&mut app, vec![pointer(hint, false)], None);
        assert_eq!(app.state.selected(), Some(EntityId::from_raw(28)));
        press(width, &mut frame, &mut app, "1:1", None);
        let (hint_screen, _) = frame(&mut app, vec![], Some(&shot("actual")));
        text(&hint_screen, "Click or press E to add one");
        press(width, &mut frame, &mut app, "1:1", None);
        press(width, &mut frame, &mut app, "1280 × 720", None);
        press(width, &mut frame, &mut app, "720 × 1280", None);
        frame(
            &mut app,
            vec![PointerMoved(pos2(400., 600.))],
            Some(&shot("vertical")),
        );
        assert_eq!(app.viewport.as_ref().unwrap().size, [720, 1280]);
        verify_render(&app, Language::Russian);
        press(width, &mut frame, &mut app, "Back to Scene", None);
        assert!(app.hud.is_none());
        assert_eq!(app.state.world().world_data(), before);
        assert!(app.state.can_redo() && !app.state.is_dirty());
    }
}

#[test]
fn hud_scale_input_snapshot_keeps_scene_lighting() {
    let (mut ui, id) = sample("Launch", 180.);
    let mut environment = ui.app.state.world().environment().clone();
    environment.lights.clear();
    ui.app
        .state
        .world_mut()
        .unwrap()
        .set_environment(environment.clone());
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Test Input");
    let canvas = ui.app.hud.as_ref().unwrap();
    assert!(canvas.testing());
    assert_eq!(canvas.world(&ui.app.state).environment(), &environment);
    assert_eq!(ui.app.state.selected(), Some(id));
    assert_eq!(ui.app.state.world().world_data(), before);
}
