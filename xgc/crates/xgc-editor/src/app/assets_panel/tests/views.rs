//! 通过可见控件验证检索、定位与刷新。用同名文件和真实磁盘删除检查错选。
use super::*;

fn open(project: &Project) -> (EditorApp<'static>, egui::Context) {
    let mut app = project.app();
    let ctx = egui::Context::default();
    crate::app::install_fonts(&ctx);
    ctx.style_mut(|s| s.animation_time = 0.);
    app.content_open = Some(true);
    render(&mut app, &ctx, vec![]);
    (app, ctx)
}

fn hit(app: &mut EditorApp<'_>, ctx: &egui::Context, label: &str) {
    render(app, ctx, vec![]);
    let screen = render(app, ctx, vec![]);
    let pos = text_position(&screen, label);
    render(app, ctx, vec![egui::Event::PointerMoved(pos)]);
    click(app, ctx, pos);
}

#[test]
fn asset_browser_list_and_cards_use_the_same_path() {
    let project = Project::new();
    project.write("Assets/nested/Kit.lua");
    let (mut app, ctx) = open(&project);
    hit(&mut app, &ctx, "List");
    hit(&mut app, &ctx, "Kit.lua");
    assert_eq!(app.selected_asset.as_deref(), Some("Assets/nested/Kit.lua"));
    text_position(&render(&mut app, &ctx, vec![]), "Assets/nested");
    hit(&mut app, &ctx, "Grid");
    hit(&mut app, &ctx, "Kit.lua");
    assert_eq!(app.selected_asset.as_deref(), Some("Assets/nested/Kit.lua"));
    assert!(!app.state.is_dirty() && !app.state.can_undo());
}

#[test]
fn asset_browser_same_names_show_shortest_distinguishing_suffix() {
    let project = Project::new();
    for branch in ["First", "Second"] {
        std::fs::create_dir_all(project.root().join(format!("Assets/{branch}/AI"))).unwrap();
        project.write(&format!("Assets/{branch}/AI/Brain.lua"));
    }
    let (mut app, ctx) = open(&project);
    hit(&mut app, &ctx, "Search assets");
    render(&mut app, &ctx, vec![egui::Event::Text("brain".into())]);
    for branch in ["First", "Second"] {
        hit(&mut app, &ctx, &format!("{branch}/AI"));
        assert_eq!(
            app.selected_asset,
            Some(format!("Assets/{branch}/AI/Brain.lua"))
        );
    }
    assert!(!app.state.is_dirty() && !app.state.can_undo());
}

#[test]
fn asset_browser_broken_thumbnail_retries_after_refresh() {
    let project = Project::new();
    project.write("Assets/Box.glb");
    let (mut app, ctx) = open(&project);
    let mut error = false;
    for _ in 0..60 {
        let output = render(&mut app, &ctx, vec![]);
        if output
            .shapes
            .iter()
            .any(|item| matches!(&item.shape,Shape::Text(t) if t.galley.text()=="Preview failed"))
        {
            error = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(error, "损坏的模型应显示缩略图错误");
    let src =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame/Resources/Box.glb");
    std::fs::copy(src, project.root().join("Assets/Box.glb")).unwrap();
    hit(&mut app, &ctx, "Refresh");
    for _ in 0..80 {
        let output = render(&mut app, &ctx, vec![]);
        if output.shapes.iter().any(|item| matches!(&item.shape, Shape::Mesh(m) if matches!(m.texture_id,egui::TextureId::Managed(id) if id>0))) {
            assert!(!project.root().join("Assets/Box.glb.meta").exists());
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("修复并刷新后应加载真实网格缩略图");
}

#[test]
fn asset_browser_filter_or_clear_and_stale_hidden_selection() {
    let project = Project::new();
    for name in ["Assets/Kit.lua", "Assets/Ground.mat", "Assets/box.glb"] {
        project.write(name);
    }
    let (mut app, ctx) = open(&project);
    hit(&mut app, &ctx, "Kit.lua");
    hit(&mut app, &ctx, "All types");
    hit(&mut app, &ctx, "model");
    hit(&mut app, &ctx, "material");
    render(
        &mut app,
        &ctx,
        vec![egui::Event::PointerMoved(egui::pos2(5., 5.))],
    );
    click(&mut app, &ctx, egui::pos2(5., 5.));
    let screen = render(&mut app, &ctx, vec![]);
    text_position(&screen, "2 / 3");
    for name in ["Ground.mat", "box.glb"] {
        text_position(&screen, name);
    }
    assert!(!screen
        .shapes
        .iter()
        .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text()=="Kit.lua")));
    hit(&mut app, &ctx, "Reset");
    text_position(&render(&mut app, &ctx, vec![]), "Kit.lua");
    assert_eq!(app.selected_asset.as_deref(), Some("Assets/Kit.lua"));
}

#[test]
fn asset_browser_folder_tree_back_forward_pin_and_refresh() {
    let project = Project::new();
    project.write("Assets/Root.lua");
    project.write("Assets/nested/Child.lua");
    let (mut app, ctx) = open(&project);
    hit(&mut app, &ctx, "Folders");
    hit(&mut app, &ctx, "nested");
    hit(&mut app, &ctx, "Pin");
    hit(&mut app, &ctx, "Back");
    text_position(&render(&mut app, &ctx, vec![]), "Root.lua");
    hit(&mut app, &ctx, "Forward");
    hit(&mut app, &ctx, "Child.lua");
    text_position(&render(&mut app, &ctx, vec![]), "Unpin");
    assert_eq!(
        app.selected_asset.as_deref(),
        Some("Assets/nested/Child.lua")
    );
    std::fs::remove_file(project.root().join("Assets/nested/Child.lua")).unwrap();
    std::fs::remove_dir(project.root().join("Assets/nested")).unwrap();
    hit(&mut app, &ctx, "Refresh");
    text_position(&render(&mut app, &ctx, vec![]), "Root.lua");
    assert!(app.selected_asset.is_none());
    assert!(!app.state.is_dirty() && !app.state.can_undo());
}

#[test]
fn asset_browser_search_reset_restores_the_scroll_and_filters_target_actions() {
    let project = Project::new();
    for i in 0..80 {
        project.write(&format!("Assets/{i:02}.lua"));
    }
    let (mut app, ctx) = open(&project);
    hit(&mut app, &ctx, "List");
    let pos = text_position(&render(&mut app, &ctx, vec![]), "00.lua");
    render(
        &mut app,
        &ctx,
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0., -351.),
                modifiers: Default::default(),
            },
        ],
    );
    let row = |app: &mut EditorApp<'_>| {
        for _ in 0..45 {
            render(app, &ctx, vec![]);
        }
        let screen = render(app, &ctx, vec![]);
        screen
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t)
                    if t.galley.text().ends_with(".lua")
                        && !t.galley.text().contains('/')
                        && s.clip_rect.contains_rect(s.shape.visual_bounding_rect()) =>
                {
                    Some((t.galley.text().to_string(), t.pos.y))
                }
                _ => None,
            })
            .unwrap()
    };
    let before = row(&mut app);
    assert_ne!(before.0, "00.lua");
    hit(&mut app, &ctx, &before.0);
    let selected = app.visible_asset().unwrap().to_owned();
    hit(&mut app, &ctx, "Search assets");
    render(&mut app, &ctx, vec![egui::Event::Text("00.lua".into())]);
    assert!(
        app.visible_asset().is_none(),
        "隐藏项不能作为反查或创建模型的默认目标"
    );
    hit(&mut app, &ctx, "Reset");
    assert_eq!(app.visible_asset(), Some(selected.as_str()));
    assert_eq!(row(&mut app), before);
}

#[test]
fn asset_browser_favorites_survive_reopen_and_reject_broken_preferences() {
    let project = Project::new();
    let personal = crate::scratch::Scratch::new();
    let tools = personal.0.join("tools.json");
    let file = personal
        .0
        .join("favorites-ab1234567890abcdeffedcba09876543.json");
    let start = || {
        let mut app = project.app();
        app.content_open = Some(true);
        app.enable_tools(tools.clone());
        let ctx = egui::Context::default();
        crate::app::install_fonts(&ctx);
        ctx.style_mut(|s| s.animation_time = 0.);
        hit(&mut app, &ctx, "Folders");
        (app, ctx)
    };
    let (mut app, ctx) = start();
    hit(&mut app, &ctx, "nested");
    hit(&mut app, &ctx, "Pin");
    assert!(file.exists());
    let (mut app, ctx) = start();
    hit(&mut app, &ctx, "Assets/nested");
    text_position(&render(&mut app, &ctx, vec![]), "Unpin");
    std::fs::write(&file, b"??").unwrap();
    let (mut app, ctx) = start();
    hit(&mut app, &ctx, "nested");
    hit(&mut app, &ctx, "Pin");
    assert_eq!(std::fs::read(file).unwrap(), b"??");
    assert!(app
        .status
        .as_deref()
        .unwrap()
        .contains("Cannot read favorites"));
}

#[test]
fn asset_browser_refresh_includes_files_past_two_thousand() {
    let project = Project::new();
    for i in 0..2_000 {
        project.write(&format!("Assets/{i:04}.lua"));
    }
    let app = project.app();
    assert_eq!(app.state.browser_assets().files.len(), 2_000);
    project.write("Assets/zz.lua");
    let scan = app.state.browser_assets();
    assert_eq!(scan.files.len(), 2_001);
    assert_eq!(scan.files.last().unwrap().path, "Assets/zz.lua");
}

#[test]
fn asset_browser_context_actions_use_the_clicked_path_even_when_another_is_selected() {
    let project = Project::new();
    for path in ["Assets/Kit.lua", "Assets/nested/Kit.lua"] {
        project.write(path);
    }
    let (mut app, ctx) = open(&project);
    hit(&mut app, &ctx, "Assets");
    assert_eq!(app.selected_asset.as_deref(), Some("Assets/Kit.lua"));
    let context = |app: &mut EditorApp<'_>, command: &str| {
        let button = |app: &mut EditorApp<'_>, label: &str, button: egui::PointerButton| {
            render(app, &ctx, vec![]);
            let screen = render(app, &ctx, vec![]);
            let pos = text_position(&screen, label);
            render(app, &ctx, vec![egui::Event::PointerMoved(pos)]);
            let click = |pressed| egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Default::default(),
            };
            render(app, &ctx, vec![click(true)]);
            render(app, &ctx, vec![click(false)])
        };
        button(app, "nested", egui::PointerButton::Secondary);
        button(app, command, egui::PointerButton::Primary)
    };
    let out = context(&mut app, "Copy Path");
    assert_eq!(out.platform_output.copied_text, "Assets/nested/Kit.lua");
    assert_eq!(app.selected_asset.as_deref(), Some("Assets/Kit.lua"));
    context(&mut app, "Dependencies");
    let view = render(&mut app, &ctx, vec![]);
    text_position(&view, "Assets/nested/Kit.lua");
    assert_eq!(app.selected_asset.as_deref(), Some("Assets/nested/Kit.lua"));
    hit(&mut app, &ctx, "Close");
    context(&mut app, "Show Folder");
    assert_eq!(app.browser.folders.current, "Assets/nested");
    assert_eq!(app.visible_asset(), Some("Assets/nested/Kit.lua"));
    assert!(!app.state.is_dirty() && !app.state.can_undo());
}

#[test]
fn asset_browser_discards_inflight_previews_on_project_switch_and_refresh() {
    let old = Project::new();
    let new = Project::new();
    let path = "Assets/Probe.mat";
    let paint = |project: &Project, tint: &str| {
        std::fs::write(
            project.root().join(path),
            format!("(base_color: ({tint},1.0), metallic: 0.2, roughness: 0.5)"),
        )
        .unwrap()
    };
    paint(&old, "1.0,0.0,0.0");
    paint(&new, "0.0,0.0,1.0");
    let (mut app, ctx) = open(&old);
    app.state = EditorState::open(new.root()).unwrap();
    app.project_changed(&ctx, None);
    app.content_open = Some(true);
    let check = |app: &mut EditorApp<'_>, expected: egui::Color32, wrong: egui::Color32| {
        for _ in 0..80 {
            let screen = render(app, &ctx, vec![]);
            let has = |color| {
                screen.shapes.iter().any(
                    |s| matches!(&s.shape,Shape::Rect(r) if r.fill==color && r.rect.width()>20.),
                )
            };
            assert!(!has(wrong), "沿用了旧工程或刷新前的色块");
            if has(expected) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("找不到新材质色块");
    };
    check(&mut app, egui::Color32::BLUE, egui::Color32::RED);
    paint(&new, "1.0,0.0,0.0");
    hit(&mut app, &ctx, "Refresh");
    check(&mut app, egui::Color32::RED, egui::Color32::BLUE);
    assert!(!old.root().join("Assets/Probe.mat.meta").exists());
    assert!(!new.root().join("Assets/Probe.mat.meta").exists());
}

#[test]
#[ignore = "需要 GPU，复核实际 --ui-shot 的异步色块"]
fn asset_browser_cli_waits_for_visible_thumbnails() {
    let project = Project::new();
    for number in 0..4 {
        std::fs::write(
            project.root().join(format!("Assets/Tint{number}.mat")),
            "(base_color:(0.2,0.4,0.8,1.0),metallic:0.0,roughness:0.4)",
        )
        .unwrap();
    }
    let tmp = crate::scratch::Scratch::new();
    let file = tmp.0.join("screen.png");
    crate::ui_shot(Some(project.root().into()), 1440, 900, file.clone()).unwrap();
    let image = xgc_render::ImageData::load(&file).unwrap();
    let blue = image
        .rgba
        .chunks(1440)
        .skip(760)
        .take(110)
        .flatten()
        .filter(|[r, g, b, _]| {
            (122..=126).contains(r) && (168..=172).contains(g) && (229..=233).contains(b)
        })
        .count();
    assert!(blue > 3500, "四张材质基色色块未呈现，仅有 {blue} 像素");
}

#[test]
fn asset_browser_place_button_keeps_neighbor_click_target() {
    let project = Project::new();
    project.write("Assets/A.prefab.json");
    project.write("Assets/B.wav");
    let (mut app, ctx) = open(&project);
    let other = text_position(&render(&mut app, &ctx, vec![]), "B.wav");
    hit(&mut app, &ctx, "A.prefab.json");
    let selected = render(&mut app, &ctx, vec![]);
    text_position(&selected, "Place");
    assert_eq!(
        other,
        text_position(&selected, "B.wav"),
        "放置按钮挤动了相邻资源"
    );
    click(&mut app, &ctx, other);
    assert_eq!(app.selected_asset.as_deref(), Some("Assets/B.wav"));
}

#[test]
fn asset_browser_tail_material_resolves_after_move_and_refresh() {
    use crate::resource_ops::Binding;
    let project = Project::new();
    for i in 0..2_010 {
        project.write(&format!("Assets/{i:04}.txt"));
    }
    let guid = "guid://235b50780baf2866df65bddf31c31470";
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame/Resources/Materials");
    let old = "Assets/zRiver.mat";
    let new = "Assets/nested/zRiver.mat";
    for ext in ["", ".meta"] {
        std::fs::copy(
            source.join(format!("Concrete.mat{ext}")),
            project.root().join(format!("{old}{ext}")),
        )
        .unwrap();
    }
    let (mut app, ctx) = open(&project);
    hit(&mut app, &ctx, "Search assets");
    render(&mut app, &ctx, vec![egui::Event::Text("zRIVER".into())]);
    hit(&mut app, &ctx, "zRiver.mat");
    assert_eq!(app.visible_asset(), Some(old));
    app.ensure_resources();
    assert_eq!(
        app.resources.as_ref().unwrap().reference(old).unwrap(),
        guid
    );
    for ext in ["", ".meta"] {
        std::fs::rename(
            project.root().join(format!("{old}{ext}")),
            project.root().join(format!("{new}{ext}")),
        )
        .unwrap();
    }
    hit(&mut app, &ctx, "Refresh");
    assert!(app.selected_asset.is_none());
    hit(&mut app, &ctx, "zRiver.mat");
    assert_eq!(app.visible_asset(), Some(new));
    app.ensure_resources();
    let library = app.resources.as_ref().unwrap();
    assert_eq!(library.resolve(Binding::Material, guid), Some(new));
    assert!(library.reference(old).is_err());
    assert!(!app.state.is_dirty() && !app.state.can_undo());
}

#[test]
#[ignore = "手工测量固定查询连续重绘，串行运行"]
fn asset_browser_steady_query_cost() {
    let project = Project::new();
    for i in 0..2_000 {
        project.write(&format!("Assets/{i:04}.txt"));
    }
    let (mut app, ctx) = open(&project);
    app.asset_query = "1999.txt".into();
    let first = render(&mut app, &ctx, vec![]);
    text_position(&first, "1999.txt");
    let now = std::time::Instant::now();
    for _ in 0..100 {
        render(&mut app, &ctx, vec![]);
    }
    eprintln!("100 次固定检索重绘 {:?}", now.elapsed());
}

#[test]
fn asset_browser_reset_reveals_the_filtered_selection_below_the_fold() {
    let project = Project::new();
    for i in 0..120 {
        project.write(&format!("Assets/{i:04}.txt"));
    }
    project.write("Assets/Zulu.lua");
    let (mut app, ctx) = open(&project);
    hit(&mut app, &ctx, "Search assets");
    render(&mut app, &ctx, vec![egui::Event::Text("zulu".into())]);
    hit(&mut app, &ctx, "Zulu.lua");
    hit(&mut app, &ctx, "Reset");
    render(&mut app, &ctx, vec![]);
    let view = render(&mut app, &ctx, vec![]);
    let pos = text_position(&view, "Zulu.lua");
    assert!(pos.y < 700.);
    assert_eq!(app.visible_asset(), Some("Assets/Zulu.lua"));
}

#[test]
fn links_script_missing_literal_refresh_and_return_are_read_only() {
    let project = Project::new();
    let lua = project.root().join("Assets/Driver.lua");
    let source = br#"local material = 'Assets/nested/Tree.mat'
local runtime = 'Assets/' .. name .. '.wav'
-- "Assets/Comment.mat"
"#;
    std::fs::write(&lua, source).unwrap();
    let (mut app, ctx) = open(&project);
    hit(&mut app, &ctx, "Driver.lua");
    hit(&mut app, &ctx, "Window");
    hit(&mut app, &ctx, "Dependencies");
    let out = render(&mut app, &ctx, vec![]);
    text_position(&out, "Missing   Assets/nested/Tree.mat");
    text_position(&out, "Dynamic Lua paths");
    let pos = text_position(&out, "Copy Report");
    render(&mut app, &ctx, vec![egui::Event::PointerMoved(pos)]);
    let click = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    render(&mut app, &ctx, vec![click(true)]);
    let report = render(&mut app, &ctx, vec![click(false)])
        .platform_output
        .copied_text;
    assert!(report.contains("Missing   Assets/nested/Tree.mat"));
    assert!(report.contains("Dynamic Lua paths"));
    assert!(!report.contains("Comment.mat"));
    project.write("Assets/nested/Tree.mat");
    hit(&mut app, &ctx, "Rescan");
    hit(&mut app, &ctx, "Assets/nested/Tree.mat");
    text_position(&render(&mut app, &ctx, vec![]), "Used by 1");
    hit(&mut app, &ctx, "Back");
    text_position(&render(&mut app, &ctx, vec![]), "Uses 1");
    hit(&mut app, &ctx, "Forward");
    hit(&mut app, &ctx, "Dock Right");
    hit(&mut app, &ctx, "Maximize");
    hit(&mut app, &ctx, "Restore");
    hit(&mut app, &ctx, "Close");
    hit(&mut app, &ctx, "Window");
    hit(&mut app, &ctx, "Dependencies");
    text_position(&render(&mut app, &ctx, vec![]), "Used by 1");
    assert_eq!(std::fs::read(lua).unwrap(), source);
    assert!(!app.state.is_dirty() && !app.state.can_undo());
}

#[test]
fn links_model_rejects_escaping_paths_and_rechecks_removed_input() {
    let project = Project::new();
    let path = project.root().join("Assets/Unit.gltf");
    std::fs::write(&path, br#"{"buffers":[{"uri":"../../outside.bin"}]}"#).unwrap();
    let (mut app, ctx) = open(&project);
    hit(&mut app, &ctx, "Unit.gltf");
    hit(&mut app, &ctx, "Window");
    hit(&mut app, &ctx, "Dependencies");
    text_position(
        &render(&mut app, &ctx, vec![]),
        "Invalid glTF document or external path",
    );
    project.write("Assets/mesh.bin");
    std::fs::write(&path,br#"{"buffers":[{"uri":"mesh.bin"},{"uri":"mesh.bin"},{"uri":"data:application/octet-stream;base64,AQ=="}]}"#).unwrap();
    hit(&mut app, &ctx, "Rescan");
    text_position(&render(&mut app, &ctx, vec![]), "Uses 1");
    hit(&mut app, &ctx, "Assets/mesh.bin");
    std::fs::remove_file(project.root().join("Assets/mesh.bin")).unwrap();
    hit(&mut app, &ctx, "Rescan");
    let screen = render(&mut app, &ctx, vec![]);
    text_position(&screen, "File no longer indexed");
    text_position(&screen, "Used by 1");
    hit(&mut app, &ctx, "Back");
    text_position(&render(&mut app, &ctx, vec![]), "Missing   Assets/mesh.bin");
    assert!(!app.state.is_dirty() && !app.state.can_undo());
}
