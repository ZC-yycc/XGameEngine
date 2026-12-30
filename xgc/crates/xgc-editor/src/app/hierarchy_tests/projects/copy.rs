//! 另存预览的文件和草稿必须与真正写入的版本一致。
use super::*;

fn preview(ui: &mut HierarchyUi<'_>, target: &Path) {
    click(ui, "Save As");
    enter(ui, target.to_str().unwrap());
    click(ui, "Review Copy");
    ui.frame(vec![]);
}

#[test]
fn save_as_is_a_workspace_and_does_not_open_a_modal_or_write() {
    let source = static_project();
    let target = Scratch::new();
    let dest = target.0.join("另一工程");
    let mut ui = HierarchyUi::with_state(EditorState::open(&source.0).unwrap(), 1280);
    click(&mut ui, "Entity");
    let world = ui.app.state.world().world_data();
    let original = fs::read(source.0.join("showcase.json")).unwrap();
    click(&mut ui, "Save As");
    assert!(ui.app.prompt.is_none(), "另存挡住了工作区");
    enter(&mut ui, dest.to_str().unwrap());
    click(&mut ui, "Review Copy");
    let screen = ui.frame(vec![]);
    for label in [
        "Current project",
        "Destination",
        "New game ID",
        "Free space",
        "Draft",
        "Save and Switch",
        "Dock Right",
    ] {
        text(&screen, label);
    }
    click(&mut ui, "Dock Right");
    click(&mut ui, "Close");
    click(&mut ui, "Window");
    click(&mut ui, "Save Project As");
    text(&ui.frame(vec![]), dest.to_str().unwrap());
    click(&mut ui, "Cancel");
    assert!(!dest.exists());
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    assert_eq!(ui.app.state.world().world_data(), world);
    assert_eq!(fs::read(source.0.join("showcase.json")).unwrap(), original);
}

#[test]
fn same_length_asset_replacement_must_be_reviewed_again() {
    let source = static_project();
    let tmp = Scratch::new();
    let dest = tmp.0.join("副本");
    let file = source.0.join("Resources/scene.txt");
    fs::create_dir(source.0.join("Resources")).unwrap();
    fs::write(&file, "111").unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&source.0).unwrap(), 1440);
    click(&mut ui, "Entity");
    let original = fs::read(source.0.join("showcase.json")).unwrap();
    preview(&mut ui, &dest);
    fs::write(&file, "222").unwrap();
    click(&mut ui, "Save and Switch");
    assert!(!dest.exists(), "未确认就复制了外部替换的内容");
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    text(&ui.frame(vec![]), "Review Copy");
    click(&mut ui, "Review Copy");
    click(&mut ui, "Save and Switch");
    assert_eq!(fs::read(dest.join("Resources/scene.txt")).unwrap(), b"222");
    assert_ne!(
        load_project(&source.0.join("project.xgc")).unwrap().game_id,
        load_project(&dest.join("project.xgc")).unwrap().game_id
    );
    assert_eq!(fs::read(source.0.join("showcase.json")).unwrap(), original);
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn inventory_matches_exact_saved_bytes_and_excludes_user_data() {
    use xgc_store::project::CopyKind;
    let source = static_project();
    let tmp = Scratch::new();
    let dest = tmp.0.join("副本");
    let mut state = EditorState::open(&source.0).unwrap();
    state.spawn_entity("草稿").unwrap();
    for path in [
        "Resources/notes.txt",
        "Saves/slot.bin",
        "target/release.txt",
        ".git/HEAD",
        "notes.txt",
    ] {
        let file = source.0.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "author").unwrap();
    }
    let plan = state.review_project_copy(&dest).unwrap();
    assert!(!dest.exists());
    assert_ne!(
        plan.game_id(),
        &load_project(&source.0.join("project.xgc")).unwrap().game_id
    );
    assert_eq!(
        plan.entries()
            .filter(|(_, kind, _)| *kind == CopyKind::Draft)
            .count(),
        1
    );
    for skipped in ["Saves", "target", ".git", "notes.txt"] {
        assert!(plan
            .entries()
            .any(|(p, kind, _)| p == Path::new(skipped) && kind == CopyKind::Skip));
    }
    state.accept_project_copy(&plan).unwrap();
    let mut sum = 0;
    for (path, kind, bytes) in plan.entries() {
        let file = dest.join(path);
        match kind {
            CopyKind::Skip => assert!(!file.exists()),
            CopyKind::Folder => assert!(file.is_dir()),
            _ => {
                assert_eq!(fs::metadata(&file).unwrap().len(), bytes, "{file:?}");
                sum += bytes;
            }
        }
    }
    assert_eq!(sum, plan.bytes());
    assert_eq!(
        fs::read(dest.join("Resources/notes.txt")).unwrap(),
        b"author"
    );
    assert_eq!(
        plan.game_id(),
        &load_project(&dest.join("project.xgc")).unwrap().game_id
    );
}

#[test]
fn changed_draft_or_new_destination_must_not_commit_a_stale_review() {
    let source = static_project();
    let tmp = Scratch::new();
    let target = tmp.0.join("another");
    let mut ui = HierarchyUi::with_state(EditorState::open(&source.0).unwrap(), 1280);
    let plan = ui.app.state.review_project_copy(&target).unwrap();
    click(&mut ui, "Entity");
    assert!(ui.app.state.accept_project_copy(&plan).is_err());
    assert!(!target.exists());
    preview(&mut ui, &target);
    click(&mut ui, "Entity");
    text(&ui.frame(vec![]), "Scene changed. Review the copy again.");
    click(&mut ui, "Save and Switch");
    assert!(!target.exists());
    click(&mut ui, "Review Copy");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("existing.txt"), "keep").unwrap();
    click(&mut ui, "Save and Switch");
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
    assert_eq!(fs::read(target.join("existing.txt")).unwrap(), b"keep");
}

#[test]
fn choose_a_copy_parent_without_writing_or_overwriting_the_current_path() {
    let source = static_project();
    let tmp = Scratch::new();
    let base = tmp.0.join("星光");
    let target = tmp.0.join("星光-Copy");
    let mut state = EditorState::open(&source.0).unwrap();
    state.save_project_as(&base).unwrap();
    let mut ui = HierarchyUi::with_state(state, 1280);
    click(&mut ui, "Save As");
    click(&mut ui, "Browse");
    click(&mut ui, "Use Folder");
    click(&mut ui, "Review Copy");
    text(&ui.frame(vec![]), "New game ID");
    click(&mut ui, "Browse");
    click(&mut ui, "Back to Form");
    assert!(!target.exists());
    click(&mut ui, "Save and Switch");
    assert!(target.join("project.xgc").exists());
    assert_eq!(
        ui.app.state.project_root().unwrap().canonicalize().unwrap(),
        target.canonicalize().unwrap()
    );
}
