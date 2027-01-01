//! 另存工程时核对根目录、引用、冲突与原件。
use super::*;
mod session;

#[cfg(any(unix, windows))]
#[test]
fn linked_content_is_not_followed() {
    let source = static_project();
    let other = Scratch::new();
    let link = source.0.join("Resources");
    let target = other.0.join("copy");
    fs::write(other.0.join("file.meta"), "outside").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&other.0, &link).unwrap();
    #[cfg(windows)]
    assert!(std::process::Command::new("cmd.exe")
        .args(["/D", "/C", "mklink", "/J"])
        .arg(&link)
        .arg(&other.0)
        .output()
        .unwrap()
        .status
        .success());
    let mut state = EditorState::open(&source.0).unwrap();
    assert!(state.save_project_as(&target).unwrap_err().contains("链接"));
    assert!(!target.exists());
    assert_eq!(fs::read(other.0.join("file.meta")).unwrap(), b"outside");
}

#[test]
fn game_export_copy_keeps_settings_and_notices_without_extra_root_files() {
    let source = static_project();
    let other = Scratch::new();
    let target = other.0.join("副本");
    for name in ["export.windows.json", "PROJECT-LICENSES.txt", "notes.txt"] {
        fs::write(source.0.join(name), name).unwrap();
    }
    let mut state = EditorState::open(&source.0).unwrap();
    state.save_project_as(&target).unwrap();
    for name in ["export.windows.json", "PROJECT-LICENSES.txt"] {
        assert_eq!(fs::read_to_string(target.join(name)).unwrap(), name);
    }
    assert!(!target.join("notes.txt").exists());
}

#[test]
fn nested_declarations_and_direct_assets_are_independent_and_clean_files_are_exact() {
    let source = static_project();
    let other = Scratch::new();
    let target = other.0.join("new");
    let root = &source.0;
    let manifest = root.join("project.xgc");
    let mut data = xgc_store::load_project(&manifest).unwrap();
    data.search_paths.push("Custom/Lookup".into());
    data.input = Some("Config/keyboard.map".into());
    data.scene_catalog = xgc_store::SceneCatalog::from_world_paths(
        "Levels/showcase.json",
        ["Levels/showcase.json", "empty.json"],
    );
    xgc_store::save_project(&manifest, &data).unwrap();
    fs::create_dir(root.join("Levels")).unwrap();
    fs::rename(
        root.join("showcase.json"),
        root.join("Levels/showcase.json"),
    )
    .unwrap();
    let keep = [
        "Config/keyboard.map",
        "Custom/Lookup/table.dat",
        "Resources/ship.fbx",
        "Resources/ship.fbx.meta",
        "Sprites/test.png",
        "Scripts/ai.lua",
    ];
    let skip = [
        "Saves/slot.ron",
        "target/test.png",
        ".git/stale.meta",
        "dist/test.png",
        "project.xgc.in",
        "files.txt",
        "Plugins/trust.txt",
    ];
    for file in keep.into_iter().chain(skip) {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, file).unwrap();
    }
    let mut editor = EditorState::open(&manifest).unwrap();
    editor.save_project_as(&target).unwrap();
    let mut copy = xgc_store::load_project(&target.join("project.xgc")).unwrap();
    let original = xgc_store::load_project(&manifest).unwrap();
    assert_ne!(copy.game_id, original.game_id);
    copy.game_id = original.game_id.clone();
    assert_eq!(copy, original);
    for file in keep
        .into_iter()
        .chain(["Levels/showcase.json", "empty.json"])
    {
        assert_eq!(
            fs::read(root.join(file)).unwrap(),
            fs::read(target.join(file)).unwrap(),
            "{file}"
        );
    }
    for file in skip {
        assert!(!target.join(file).exists(), "{file}");
    }
    fs::write(target.join("Scripts/ai.lua"), "changed").unwrap();
    assert_eq!(
        fs::read(root.join("Scripts/ai.lua")).unwrap(),
        b"Scripts/ai.lua"
    );
    let paths = editor.asset_paths();
    assert_eq!(
        paths.resolve("table.dat").unwrap().canonicalize().unwrap(),
        target
            .join("Custom/Lookup/table.dat")
            .canonicalize()
            .unwrap()
    );
}

#[test]
fn invalid_destinations_and_a_broken_second_scene_leave_no_partial_copy() {
    let source = static_project();
    let other = Scratch::new();
    let target = other.0.join("new");
    let owned = other.0.join("mine");
    fs::write(&owned, "keep").unwrap();
    let mut editor = EditorState::open(&source.0).unwrap();
    let id = editor.spawn_entity("草稿").unwrap();
    for path in [
        &source.0,
        &source.0.join("nested"),
        &other.0,
        &other.0.join("no/parent"),
        &owned,
        Path::new("relative"),
    ] {
        assert!(editor.save_project_as(path).is_err(), "{path:?}");
    }
    assert_eq!(fs::read(&owned).unwrap(), b"keep");
    fs::write(source.0.join("empty.json"), "bad").unwrap();
    assert!(editor
        .save_project_as(&target)
        .unwrap_err()
        .contains("empty.json"));
    assert!(!target.exists());
    assert!(editor.can_undo() && editor.world().key(id).is_some());
    assert!(!source.0.join("nested").exists());
}

#[test]
fn copy_refuses_stale_manifest_play_and_detached_scene() {
    let source = static_project();
    let other = Scratch::new();
    let target = other.0.join("copy");
    let mut editor = EditorState::open(&source.0).unwrap();
    editor.play(Default::default()).unwrap();
    assert!(editor.save_project_as(&target).is_err());
    editor.stop();
    let file = source.0.join("project.xgc");
    let mut data = xgc_store::load_project(&file).unwrap();
    data.name = "修改".into();
    xgc_store::save_project(&file, &data).unwrap();
    assert!(editor
        .save_project_as(&target)
        .unwrap_err()
        .contains("项目清单"));
    editor.save_as(other.0.join("standalone.json")).unwrap();
    assert!(editor.save_project_as(&target).is_err());
    assert!(!target.exists());
}
