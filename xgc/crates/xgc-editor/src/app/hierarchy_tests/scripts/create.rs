//! 通过真实脚本槽新建资源。写文件和挂载是两个独立动作。
use super::{click, egui, fixture, fs, mounts, text, workspace, HierarchyUi, ID};

fn enter(ui: &mut HierarchyUi<'_>, name: &str, code: &str) {
    click(ui, "Add Script");
    click(ui, "New Lua Script");
    click(ui, "File name");
    ui.frame(vec![egui::Event::Paste(name.into())]);
    click(ui, "Lua source");
    ui.frame(vec![egui::Event::Paste(code.into())]);
}

#[test]
fn lua_create_checks_without_execution_and_mounts_only_on_apply() {
    let tmp = fixture(&[]);
    let mut ui = workspace(&tmp);
    let code = "error('must not run')\nfunction update(ctx) end";
    enter(&mut ui, "Actions", code);
    let path = tmp.0.join("Scripts/Actions.lua");
    click(&mut ui, "Check Syntax");
    text(&ui.frame(vec![]), "Syntax OK   Not executed");
    assert!(!path.exists());
    click(&mut ui, "Create File");
    assert_eq!(fs::read_to_string(path).unwrap(), code);
    text(&ui.frame(vec![]), "Scripts/Actions.lua");
    assert!(!ui.app.state.is_dirty());
    click(&mut ui, "Apply Script");
    assert_eq!(mounts(&ui.app.state, ID), ["Scripts/Actions.lua"]);
    assert!(ui.app.state.undo().unwrap());
    assert!(mounts(&ui.app.state, ID).is_empty());
    assert!(ui.app.state.redo().unwrap());
    ui.app.state.save().unwrap();
    assert_eq!(
        mounts(&workspace(&tmp).app.state, ID),
        ["Scripts/Actions.lua"]
    );
}

#[test]
fn lua_create_conflict_and_syntax_errors_leave_draft_and_original_alone() {
    let tmp = fixture(&[]);
    let mut ui = workspace(&tmp);
    let path = tmp.0.join("Scripts/Guard.lua");
    enter(&mut ui, "Guard.lua", "local n =");
    click(&mut ui, "Create File");
    text(&ui.frame(vec![]), "Syntax error at line 1");
    assert!(!path.exists());
    text(&ui.frame(vec![]), "Script draft");
    click(&mut ui, "local n =");
    ui.frame(vec![
        super::super::key(egui::Key::End),
        egui::Event::Text(" 3".into()),
    ]);
    fs::write(&path, "other author").unwrap();
    click(&mut ui, "Create File");
    text(
        &ui.frame(vec![]),
        "File already exists. Choose another name.",
    );
    text(&ui.frame(vec![]), "local n = 3");
    assert_eq!(fs::read_to_string(path).unwrap(), "other author");
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn lua_create_draft_survives_switch_close_play_and_discard_cancel() {
    let tmp = fixture(&[]);
    let mut ui = workspace(&tmp);
    enter(&mut ui, "Guard", "return 42");
    click(&mut ui, "Play");
    assert!(!ui.app.state.is_playing());
    click(&mut ui, "empty");
    assert_eq!(ui.app.state.current_scene(), Some("showcase.json"));
    let o = super::super::unsaved::request_close(&mut ui);
    assert!(o.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .contains(&egui::ViewportCommand::CancelClose));
    click(&mut ui, "Back");
    click(&mut ui, "Keep Editing");
    text(&ui.frame(vec![]), "return 42");
    click(&mut ui, "Back");
    click(&mut ui, "Discard Draft");
    text(&ui.frame(vec![]), "New Lua Script");
    assert!(ui.app.windows.pending_change().is_none());
    assert!(!tmp.0.join("Scripts/Guard.lua").exists());
}

#[test]
fn lua_create_invalid_paths_lost_metadata_and_changed_manifest_are_safe() {
    use xgc_store::{project::ScriptIssue as Issue, ProjectSession};
    let tmp = crate::app::first_frame_tests::static_project();
    let project = ProjectSession::open(&tmp.0).unwrap();
    for name in [
        "",
        "../escape",
        "..\\escape",
        "dir/test",
        "CON.lua",
        "x:stream",
        "name.",
        " file ",
        ".lua",
    ] {
        assert_eq!(
            project.create_script(name, "return 1"),
            Err(Issue::Name),
            "{name}"
        );
    }
    let file = tmp.0.join("Scripts/按键.lua");
    assert_eq!(
        project.create_script("按键", "return 2").unwrap(),
        "Scripts/按键.lua"
    );
    assert_eq!(fs::read_to_string(file).unwrap(), "return 2");
    let meta = tmp.0.join("Scripts/Other.lua.meta");
    fs::write(&meta, "left by another author").unwrap();
    assert_eq!(
        project.create_script("Other", "return 1"),
        Err(Issue::Metadata)
    );
    assert_eq!(fs::read_to_string(meta).unwrap(), "left by another author");
    fs::write(tmp.0.join("Scripts/project.xgc"), "nested").unwrap();
    assert_eq!(
        project.create_script("Child", "return 1"),
        Err(Issue::Directory)
    );
    fs::write(project.manifest_path(), "changed").unwrap();
    assert_eq!(
        project.create_script("Child", "return 1"),
        Err(Issue::Project)
    );
    assert!(!tmp.0.join("Scripts/Child.lua").exists());
}

#[test]
#[ignore = "需要 GPU 和 XGC_WINDOWS_OUTPUT"]
fn lua_create_dock_validate_bind_three_widths() {
    use super::super::gpu::{frames_at, press};
    let out = std::path::PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let tmp = fixture(&[]);
        let mut app = workspace(&tmp).app;
        let mut frame = frames_at(w, h, std::time::Instant::now);
        let shot = |tag: &str| out.join(format!("{tag}-{w}.png"));
        press(w, &mut frame, &mut app, "Add Script", None);
        press(
            w,
            &mut frame,
            &mut app,
            "New Lua Script",
            Some(&shot("list")),
        );
        press(w, &mut frame, &mut app, "File name", None);
        frame(&mut app, vec![egui::Event::Paste("Actions".into())], None);
        press(w, &mut frame, &mut app, "Lua source", None);
        let code="function update(ctx)\n    if ui_clicked(ctx, self_id(ctx)) then\n        log(ctx, 'Continue')\n    end\nend";
        frame(&mut app, vec![egui::Event::Paste(code.into())], None);
        press(w, &mut frame, &mut app, "Check Syntax", None);
        press(w, &mut frame, &mut app, "Dock Right", Some(&shot("check")));
        press(w, &mut frame, &mut app, "Maximize", Some(&shot("right")));
        press(w, &mut frame, &mut app, "Create File", Some(&shot("max")));
        assert_eq!(
            fs::read_to_string(tmp.0.join("Scripts/Actions.lua")).unwrap(),
            code
        );
        press(
            w,
            &mut frame,
            &mut app,
            "Apply Script",
            Some(&shot("apply")),
        );
        assert_eq!(mounts(&app.state, ID), ["Scripts/Actions.lua"]);
    }
}

#[test]
fn lua_create_uses_configured_script_root_and_reopens() {
    let tmp = fixture(&[]);
    let manifest = tmp.0.join("project.xgc");
    let mut config = xgc_store::load_project(&manifest).unwrap();
    config.content.scripts = "Assets/逻辑".into();
    xgc_store::save_project(&manifest, &config).unwrap();
    let mut ui = workspace(&tmp);
    enter(&mut ui, "Pause", "function update(ctx) end");
    click(&mut ui, "Create File");
    assert!(
        !tmp.0.join("Scripts/Pause.lua").exists(),
        "不能写入未登记目录"
    );
    let name = "Assets/逻辑/Pause.lua";
    assert!(tmp.0.join(name).is_file());
    click(&mut ui, "Apply Script");
    ui.app.state.save().unwrap();
    assert_eq!(mounts(&workspace(&tmp).app.state, ID), [name]);
}
