//! 真实挂载列表走属性面板、拖放和命令历史。预览只编译文本，不能运行顶层代码。
use super::{
    egui, materials::drag, text, unsaved::click, visible_text, EditorState, EntityId, HierarchyUi,
};
use crate::{app::first_frame_tests::static_project, scratch::Scratch};
use std::{fs, path::Path};
use xgc_reflect::{Component, Value};
use xgc_world::Script;

mod create;
mod reader;

const ID: EntityId = EntityId::from_raw(16);
const SPIN: &str = "guid://3f3d4e9022e87bbfb39cb545d47fafa5";
const JUMP: &str = "guid://036592f00d77acad5ddd43913b3c90d8";
const START: &str = "Scripts/start.lua";
const END: &str = "Scripts/end.lua";

fn mounts(state: &EditorState, id: EntityId) -> &[String] {
    let w = state.world();
    &w.get::<Script>(w.key(id).unwrap()).unwrap().paths
}

fn fixture(paths: &[&str]) -> Scratch {
    let tmp = static_project();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    let mut data = xgc_store::load_world(&src.join("scenes/showcase.json")).unwrap();
    data.entities.retain(|e| e.id == ID);
    let scripts = data.entities[0]
        .components
        .iter_mut()
        .find(|c| c.component == Script::ID)
        .unwrap();
    scripts.fields[0].1 = Value::List(paths.iter().map(|s| Value::String(s.to_string())).collect());
    xgc_store::save_world(&tmp.0.join("showcase.json"), &data).unwrap();
    let dir = tmp.0.join("Scripts");
    fs::create_dir_all(&dir).unwrap();
    for f in [
        "Spinner.lua",
        "Spinner.lua.meta",
        "Jumper.lua",
        "Jumper.lua.meta",
    ] {
        fs::copy(src.join("Scripts").join(f), dir.join(f)).unwrap();
    }
    fs::write(tmp.0.join(START), "error('preview must not execute')").unwrap();
    fs::write(tmp.0.join(END), "function start(ctx) end").unwrap();
    fs::write(dir.join("bad.lua"), "-- invalid\nlocal =").unwrap();
    fs::write(dir.join("wrong.mat"), "()").unwrap();
    tmp
}

fn workspace(tmp: &Scratch) -> HierarchyUi<'static> {
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(ID));
    let mut ui = HierarchyUi::with_state(state, 1280);
    ui.app.field_query = "script.lua".into();
    ui
}

#[test]
fn change_only_middle_mount_and_reopen() {
    let tmp = fixture(&[START, SPIN, END]);
    let mut ui = workspace(&tmp);
    let scene = tmp.0.join("showcase.json");
    let before = fs::read(&scene).unwrap();
    click(&mut ui, "Spinner.lua");
    let output = ui.frame(vec![]);
    text(&output, "Select Script");
    text(&output, "#16 Spinner    script.lua.paths[1]");
    assert!(visible_text(&output, "Scripts/wrong.mat").is_none());
    text(&output, "Scripts/bad.lua");
    click(&mut ui, "Search Script paths");
    ui.frame(vec![egui::Event::Text("juMP".into())]);
    assert!(visible_text(&ui.frame(vec![]), "Scripts/bad.lua").is_none());
    click(&mut ui, "Scripts/Jumper.lua");
    click(&mut ui, "Apply Script");
    assert_eq!(mounts(&ui.app.state, ID), [START, JUMP, END]);
    ui.app.state.undo().unwrap();
    assert_eq!(mounts(&ui.app.state, ID), [START, SPIN, END]);
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
    ui.app.state.redo().unwrap();
    assert_eq!(fs::read(&scene).unwrap(), before);
    click(&mut ui, "Save");
    assert_eq!(
        mounts(&EditorState::open(&tmp.0).unwrap(), ID),
        [START, JUMP, END]
    );
}

#[test]
fn append_checks_syntax_without_executing_and_rechecks_source_before_apply() {
    let tmp = fixture(&[]);
    let mut ui = workspace(&tmp);
    click(&mut ui, "Add Script");
    click(&mut ui, "Scripts/bad.lua");
    text(&ui.frame(vec![]), "Syntax error at line 2");
    click(&mut ui, "Apply Script");
    assert!(ui.app.windows.picker.is_some() && !ui.app.state.is_dirty());
    click(&mut ui, START);
    let out = ui.frame(vec![]);
    text(&out, "Syntax OK   Not executed");
    text(&out, "error('preview must not execute')");
    fs::write(tmp.0.join(START), "return 4").unwrap();
    click(&mut ui, "Apply Script");
    assert!(ui.app.windows.picker.is_some() && !ui.app.state.can_undo());
    click(&mut ui, "Refresh");
    click(&mut ui, "Apply Script");
    assert_eq!(mounts(&ui.app.state, ID), [START]);
    assert!(!tmp.0.join("Scripts/start.lua.meta").exists());
}

#[test]
fn drag_rejects_wrong_type_and_bad_code_then_appends_and_replaces() {
    let tmp = fixture(&[SPIN, END]);
    let mut ui = workspace(&tmp);
    drag(&mut ui, "wrong.mat", "Spinner.lua");
    assert!(ui.app.status.as_deref().unwrap().contains("paths[0]"));
    drag(&mut ui, "bad.lua", "Add Script");
    assert!(!ui.app.state.can_undo());
    drag(&mut ui, "Jumper.lua", "Add Script");
    assert_eq!(mounts(&ui.app.state, ID), [SPIN, END, JUMP]);
    drag(&mut ui, "start.lua", "end.lua");
    assert_eq!(mounts(&ui.app.state, ID), [SPIN, START, JUMP]);
    ui.app.state.undo().unwrap();
    assert_eq!(mounts(&ui.app.state, ID), [SPIN, END, JUMP]);
}

#[test]
fn missing_mount_is_located_by_index_and_cancel_does_not_edit() {
    let tmp = fixture(&[SPIN, "gone.lua", SPIN]);
    let mut ui = workspace(&tmp);
    ui.app.state.select(None);
    click(&mut ui, "Content Browser");
    click(&mut ui, "Scripts");
    text(&ui.frame(vec![]), "Broken references 1");
    click(&mut ui, "#16  paths[1]    showcase.json    Spinner");
    assert_eq!(ui.app.state.selected(), Some(ID));
    assert_eq!(ui.app.field_query, "script.lua");
    click(&mut ui, "Broken reference");
    text(&ui.frame(vec![]), "#16 Spinner    script.lua.paths[1]");
    click(&mut ui, "Scripts/Spinner.lua");
    let out = ui.frame(vec![]);
    text(&out, "References 2");
    text(&out, "#16  paths[0]    showcase.json    Spinner");
    text(&out, "#16  paths[2]    showcase.json    Spinner");
    click(&mut ui, "Cancel");
    assert!(!ui.app.state.is_dirty());
    assert_eq!(mounts(&ui.app.state, ID), [SPIN, "gone.lua", SPIN]);
}

#[test]
fn dispatch_uses_saved_order_and_removing_one_mount_has_no_empty_placeholder() {
    let tmp = fixture(&[START, END]);
    for (file, x) in [(START, 10), (END, 20)] {
        fs::write(
            tmp.0.join(file),
            format!("function start(ctx) set_pos(ctx,{x},1,2) end"),
        )
        .unwrap();
    }
    let verify = |state: &mut EditorState, x: f32| {
        let before = state.world().world_data();
        state.play(Default::default()).unwrap();
        assert!(state
            .bind_resources(crate::resource_ops::Binding::Script(Some(0)), &[ID], None)
            .is_err());
        state.pause();
        state.step().unwrap().unwrap();
        assert_eq!(state.entity_position(ID).unwrap()[0], x);
        state.stop();
        assert_eq!(state.world().world_data(), before);
    };
    let mut ui = workspace(&tmp);
    verify(&mut ui.app.state, 20.);
    click(&mut ui, "Down");
    assert_eq!(mounts(&ui.app.state, ID), [END, START]);
    click(&mut ui, "Save");
    let mut ui = workspace(&tmp);
    verify(&mut ui.app.state, 10.);
    click(&mut ui, "end.lua");
    click(&mut ui, "Remove Script");
    assert_eq!(mounts(&ui.app.state, ID), [START]);
    ui.app.state.undo().unwrap();
    assert_eq!(mounts(&ui.app.state, ID), [END, START]);
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn locating_a_mount_in_another_scene_respects_dirty_draft_and_scrolls_to_its_index() {
    let tmp = fixture(&[SPIN]);
    let mut ui = workspace(&tmp);
    let mut data = ui.app.state.world().world_data();
    let other = EntityId::from_raw(20);
    data.entities[0].id = other;
    let mut paths = vec![Value::String(END.into()); 24];
    paths.push(Value::String("Scripts/Spinner.lua".into()));
    data.entities[0]
        .components
        .iter_mut()
        .find(|c| c.component == Script::ID)
        .unwrap()
        .fields[0]
        .1 = Value::List(paths);
    xgc_store::save_world(&tmp.0.join("empty.json"), &data).unwrap();
    fs::create_dir_all(tmp.0.join("Prefabs")).unwrap();
    xgc_store::save_prefab(
        &tmp.0.join("Prefabs/test.prefab.json"),
        &xgc_store::PrefabDefinition::Flat { world: data },
    )
    .unwrap();
    click(&mut ui, "Spinner.lua");
    let out = ui.frame(vec![]);
    text(&out, "References 3");
    text(
        &out,
        "#20  paths[24]    Prefabs/test.prefab.json    Spinner",
    );
    click(&mut ui, "Scripts/Jumper.lua");
    click(&mut ui, "Apply Script");
    click(&mut ui, "Jumper.lua");
    click(&mut ui, "Scripts/Spinner.lua");
    text(&ui.frame(vec![]), "References 2");
    click(&mut ui, "#20  paths[24]    empty.json    Spinner");
    click(&mut ui, "Cancel");
    assert!(ui.app.state.is_dirty());
    click(&mut ui, "Jumper.lua");
    click(&mut ui, "Scripts/Spinner.lua");
    click(&mut ui, "#20  paths[24]    empty.json    Spinner");
    click(&mut ui, "Save and Open");
    assert_eq!(ui.app.state.selected(), Some(other));
    assert_eq!(ui.app.field_query, "script.lua");
    for _ in 0..20 {
        ui.frame(vec![]);
    }
    text(&ui.frame(vec![]), "[24]");
    click(&mut ui, "Spinner.lua");
    text(&ui.frame(vec![]), "#20 Spinner    script.lua.paths[24]");
    assert_eq!(mounts(&EditorState::open(&tmp.0).unwrap(), ID), [JUMP]);
}

#[test]
fn lua_search_path_same_name_and_duplicate_guid() {
    let tmp = fixture(&["Spinner.lua"]);
    let path = tmp.0.join("project.xgc");
    let mut manifest = xgc_store::load_project(&path).unwrap();
    manifest.search_paths = vec!["Library".into(), "Scripts".into()];
    xgc_store::save_project(&path, &manifest).unwrap();
    let mut ui = workspace(&tmp);
    click(&mut ui, "Spinner.lua");
    text(&ui.frame(vec![]), "References 1");
    click(&mut ui, "Apply Script");
    assert!(!ui.app.state.is_dirty());
    fs::create_dir(tmp.0.join("Library")).unwrap();
    fs::write(tmp.0.join("Library/Spinner.lua"), "return 3").unwrap();
    fs::copy(
        tmp.0.join("Scripts/Jumper.lua.meta"),
        tmp.0.join("Scripts/start.lua.meta"),
    )
    .unwrap();
    click(&mut ui, "Spinner.lua");
    click(&mut ui, "Refresh");
    text(&ui.frame(vec![]), "References 0");
    click(&mut ui, "Library/Spinner.lua");
    text(&ui.frame(vec![]), "References 1");
    click(&mut ui, "Scripts/Jumper.lua");
    click(&mut ui, "Apply Script");
    assert!(!ui.app.state.is_dirty() && ui.app.windows.picker.is_some());
    click(&mut ui, "Library/Spinner.lua");
    click(&mut ui, "Apply Script");
    assert_eq!(mounts(&ui.app.state, ID), ["Spinner.lua"]);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn source_preview_reveals_late_syntax_error_and_never_writes() {
    let tmp = fixture(&[SPIN]);
    let mut ui = workspace(&tmp);
    fs::write(
        tmp.0.join("Scripts/bad.lua"),
        format!("{}local =", "-- 说明\r\n".repeat(59)),
    )
    .unwrap();
    let snapshot = || {
        xgc_asset::find_files(&tmp.0, |_| true)
            .unwrap()
            .into_iter()
            .map(|p| {
                (
                    fs::metadata(&p).unwrap().modified().unwrap(),
                    fs::read(&p).unwrap(),
                    p,
                )
            })
            .collect::<Vec<_>>()
    };
    let before = snapshot();
    click(&mut ui, "Spinner.lua");
    click(&mut ui, "Scripts/bad.lua");
    for _ in 0..5 {
        ui.frame(vec![]);
    }
    let out = ui.frame(vec![]);
    text(&out, "Syntax error at line 60");
    text(&out, "local =");
    click(&mut ui, "Cancel");
    assert_eq!(snapshot(), before);
    assert!(!ui.app.state.is_dirty());
}

#[test]
#[ignore = "需要 GPU 和已准备的 XGC_SAVE_PROJECT。使用全新的 XGC_SCRIPT_OUTPUT 目录"]
fn xgame_script_picker_at_three_widths() {
    use super::{gpu::press, EditorApp};
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = std::path::PathBuf::from(std::env::var_os("XGC_SCRIPT_OUTPUT").unwrap());
    for width in [1280, 1440, 1920] {
        let target = out.join(format!("脚本 试作 {width}"));
        let mut state = EditorState::load(&root, false).unwrap();
        state.save_project_as(&target).unwrap();
        let mid = "Scripts/A_Mid.lua";
        let tail = "Scripts/B_Tail.lua";
        fs::write(target.join(mid), "function start(ctx) end").unwrap();
        fs::write(
            target.join(tail),
            "function start(ctx) set_pos(ctx, 2, 1, 0) end",
        )
        .unwrap();
        let bad = target.join("Scripts/C_Bad.lua");
        fs::write(
            &bad,
            "-- 只编译，不执行\nfunction start(ctx)\n    local = 1\nend",
        )
        .unwrap();
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = super::gpu::frames(width);
        let shot = |step: &str| out.join(format!("{step}-{width}.png"));
        press(width, &mut frame, &mut app, "#16", None);
        press(width, &mut frame, &mut app, "Search properties", None);
        frame(&mut app, vec![egui::Event::Text("script.lua".into())], None);
        assert_eq!(mounts(&app.state, ID), [SPIN]);
        let scene = target.join("scenes/showcase.json");
        let before = fs::read(&scene).unwrap();
        for path in [mid, tail] {
            press(width, &mut frame, &mut app, "Add Script", None);
            press(width, &mut frame, &mut app, path, None);
            press(width, &mut frame, &mut app, "Apply Script", None);
        }
        assert_eq!(mounts(&app.state, ID), [SPIN, mid, tail]);
        press(
            width,
            &mut frame,
            &mut app,
            "A_Mid.lua",
            Some(&shot("mounts")),
        );
        press(width, &mut frame, &mut app, "Scripts/C_Bad.lua", None);
        press(
            width,
            &mut frame,
            &mut app,
            "Apply Script",
            Some(&shot("error")),
        );
        assert_eq!(mounts(&app.state, ID), [SPIN, mid, tail]);
        assert!(app.windows.picker.is_some());
        press(
            width,
            &mut frame,
            &mut app,
            "Scripts/Components/Spinner.lua",
            None,
        );
        press(
            width,
            &mut frame,
            &mut app,
            "Search Script paths",
            Some(&shot("other")),
        );
        frame(&mut app, vec![egui::Event::Text("Jumper".into())], None);
        press(width, &mut frame, &mut app, "Scripts/Jumper.lua", None);
        press(
            width,
            &mut frame,
            &mut app,
            "Apply Script",
            Some(&shot("preview")),
        );
        assert_eq!(mounts(&app.state, ID), [SPIN, JUMP, tail]);
        assert_eq!(app.original_color, None);
        press(width, &mut frame, &mut app, "Undo", Some(&shot("replaced")));
        assert_eq!(mounts(&app.state, ID), [SPIN, mid, tail]);
        press(width, &mut frame, &mut app, "Redo", None);
        assert_eq!(fs::read(&scene).unwrap(), before);
        fs::remove_file(&bad).unwrap();
        press(width, &mut frame, &mut app, "Save", None);
        app.state = EditorState::open(&target).unwrap();
        app.reset_scene_panels();
        app.refresh_assets();
        assert_eq!(mounts(&app.state, ID), [SPIN, JUMP, tail]);
        press(width, &mut frame, &mut app, "#16", None);
        if app.field_query.is_empty() {
            press(width, &mut frame, &mut app, "Search properties", None);
            frame(&mut app, vec![egui::Event::Text("script.lua".into())], None);
        }
        press(width, &mut frame, &mut app, "Jumper.lua", None);
        press(
            width,
            &mut frame,
            &mut app,
            "#17  paths[0]    scenes/showcase.json    Bouncer",
            Some(&shot("references")),
        );
        assert_eq!(app.state.selected(), Some(EntityId::from_raw(17)));
        press(width, &mut frame, &mut app, "Content Browser", None);
        press(
            width,
            &mut frame,
            &mut app,
            "Scripts",
            Some(&shot("browser")),
        );
        text(&frame(&mut app, vec![], None).0, "Broken references 0");
        assert!(!app.state.is_dirty());
    }
}

#[test]
fn mount_rows_leave_space_for_controls_and_keep_the_viewport_stable() {
    let tmp = fixture(&[SPIN, JUMP, END]);
    for width in [1280, 1440, 1920] {
        let mut ui = workspace(&tmp);
        ui.width = width;
        ui.frame(vec![]);
        let first = text(&ui.frame(vec![]), "Inspector");
        for _ in 0..24 {
            ui.frame(vec![]);
        }
        let last = text(&ui.frame(vec![]), "Inspector");
        assert!(
            (first.x - last.x).abs() < 1.,
            "{width} 属性栏漂移 {first:?} → {last:?}"
        );
    }
}

#[test]
fn resource_window_shifted_script_index_cannot_write_a_different_mount() {
    let tmp = fixture(&[START, SPIN, END]);
    let mut ui = workspace(&tmp);
    click(&mut ui, "Spinner.lua");
    click(&mut ui, "Scripts/Jumper.lua");
    ui.app
        .state
        .edit_field(
            ID,
            Script::ID.0,
            "paths",
            Value::List(vec![Value::String(SPIN.into()), Value::String(END.into())]),
        )
        .unwrap();
    click(&mut ui, "Apply Script");
    assert_eq!(
        mounts(&ui.app.state, ID),
        [SPIN, END],
        "载入选择器后槽位变化不能改写后一个脚本"
    );
    click(&mut ui, "Refresh");
    click(&mut ui, "Apply Script");
    assert_eq!(mounts(&ui.app.state, ID), [SPIN, END]);
    click(&mut ui, "Remove Script");
    assert_eq!(mounts(&ui.app.state, ID), [SPIN, END]);
    click(&mut ui, "Cancel");
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(mounts(&ui.app.state, ID), [START, SPIN, END]);
}

#[test]
fn reference_group_changed_target_never_saves_or_discards_a_draft() {
    for choice in ["Save and Open", "Discard and Open"] {
        let tmp = fixture(&[SPIN]);
        let mut ui = workspace(&tmp);
        let path = tmp.0.join("empty.json");
        let current = tmp.0.join("showcase.json");
        let before = fs::read(&current).unwrap();
        let mut other = ui.app.state.world().world_data();
        other.entities[0].id = EntityId::from_raw(20);
        xgc_store::save_world(&path, &other).unwrap();
        for button in [
            "Spinner.lua",
            "Scripts/Jumper.lua",
            "Apply Script",
            "Jumper.lua",
            "Scripts/Spinner.lua",
            "#20  paths[0]    empty.json    Spinner",
        ] {
            click(&mut ui, button);
        }
        let next = &mut other.entities[0]
            .components
            .iter_mut()
            .find(|c| c.component == Script::ID)
            .unwrap()
            .fields[0]
            .1;
        *next = Value::List(vec![Value::String(JUMP.into()), Value::String(SPIN.into())]);
        xgc_store::save_world(&path, &other).unwrap();
        click(&mut ui, choice);
        assert_eq!(ui.app.state.current_scene(), Some("showcase.json"));
        assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
        assert_eq!(mounts(&ui.app.state, ID), &[JUMP]);
        assert_eq!(fs::read(&current).unwrap(), before);
        text(
            &ui.frame(vec![]),
            "Reference changed. Return to the list and refresh.",
        );
        click(&mut ui, "Cancel");
        click(&mut ui, "Back to references");
        let out = ui.frame(vec![]);
        text(&out, "Read-only");
        text(&out, "#20  paths[1]    empty.json    Spinner");
        assert!(visible_text(&out, "Apply Script").is_none());
        click(&mut ui, "#20  paths[1]    empty.json    Spinner");
        click(&mut ui, choice);
        assert_eq!(ui.app.state.current_scene(), Some("empty.json"));
        assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(20)));
        assert_eq!(
            fs::read(&current).unwrap() == before,
            choice == "Discard and Open"
        );
    }
}

#[test]
fn reference_group_script_duplicates_restore_query_in_read_only_mode() {
    let tmp = fixture(&[SPIN, JUMP, "Scripts/Spinner.lua"]);
    let mut ui = workspace(&tmp);
    click(&mut ui, "Spinner.lua");
    click(&mut ui, "Search Script paths");
    ui.frame(vec![egui::Event::Text("sPiN".into())]);
    let out = ui.frame(vec![]);
    text(&out, "2 mounts");
    // galley.text() 包括被省略的后缀。核对字形，确保可点击的两个重复项确实能看出序号。
    for slot in ["paths[0]", "paths[2]"] {
        let painted = out.shapes.iter().any(|item| {
            let egui::Shape::Text(t) = &item.shape else {
                return false;
            };
            t.galley.text().contains("showcase.json")
                && t.galley
                    .rows
                    .iter()
                    .flat_map(|r| r.glyphs.iter().map(|g| g.chr))
                    .collect::<String>()
                    .contains(slot)
        });
        assert!(painted, "未绘制挂载序号 {slot}");
    }
    click(&mut ui, "#16  paths[2]    showcase.json    Spinner");
    text(&ui.frame(vec![]), "Located #16    script.lua.paths[2]");
    click(&mut ui, "Back to references");
    let out = ui.frame(vec![]);
    text(&out, "Read-only");
    text(&out, "sPiN");
    text(&out, "#16  paths[0]    showcase.json    Spinner");
    text(&out, "#16  paths[2]    showcase.json    Spinner");
    for absent in ["Apply Script", "Remove Script", "Scripts/Jumper.lua"] {
        assert!(visible_text(&out, absent).is_none());
    }
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}
