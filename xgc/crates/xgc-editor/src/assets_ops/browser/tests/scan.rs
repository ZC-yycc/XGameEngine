use super::*;
use crate::fixtures::tree_prefab;

#[test]
fn repeated_scans_are_ordered_complete_and_read_only() {
    let tmp = static_project();
    let dir = tmp.0.join("Resources");
    fs::create_dir_all(dir.join(".cache")).unwrap();
    for name in [".skip.lua", ".cache/hidden.glb", "model.GLB.META"] {
        fs::write(dir.join(name), "private").unwrap();
    }
    for i in (0..2002).rev() {
        fs::write(dir.join(format!("model-{i:04}.GLB")), "fixture").unwrap();
    }
    let sample = dir.join("model-0000.GLB");
    let timestamp = sample.metadata().unwrap().modified().unwrap();
    let state = EditorState::open(&tmp.0).unwrap();
    let assets = state.assets();
    assert_eq!(assets.len(), 2002);
    assert_eq!(assets.first().unwrap().path, "Resources/model-0000.GLB");
    assert_eq!(assets.last().unwrap().path, "Resources/model-2001.GLB");
    assert!(assets.iter().all(|file| file.kind == AssetKind::Model));
    assert_eq!(assets, state.assets());
    let browser = Browser::open(&state).unwrap();
    assert_eq!(browser.count(), assets.len());
    for (i, asset) in assets.iter().enumerate() {
        assert_eq!(browser.row(i).unwrap(), asset);
    }
    assert_eq!(sample.metadata().unwrap().modified().unwrap(), timestamp);
    assert_eq!(fs::read(sample).unwrap(), b"fixture");
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2005);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[cfg(windows)]
#[test]
fn windows_hidden_files_folders_and_content_roots_are_not_selectable() {
    let tmp = static_project();
    let dir = tmp.0.join("Scripts");
    fs::create_dir_all(dir.join("nested")).unwrap();
    for name in ["visible.lua", "hidden.lua", "nested/test.lua"] {
        fs::write(dir.join(name), "return 1").unwrap();
    }
    let hide = |path: &std::path::Path| {
        assert!(std::process::Command::new("attrib.exe")
            .arg("+H")
            .arg(path)
            .status()
            .unwrap()
            .success());
    };
    hide(&dir.join("hidden.lua"));
    hide(&dir.join("nested"));
    let state = EditorState::open(&tmp.0).unwrap();
    let mut browser = Browser::open(&state).unwrap();
    assert_eq!(browser.count(), 1);
    assert_eq!(browser.row(0).unwrap().path, "Scripts/visible.lua");
    assert!(!browser.visit("Scripts/nested"));
    let hit = browser.hit(0).unwrap();
    hide(&dir);
    browser.refresh(&state).unwrap();
    assert_eq!(browser.total(), 0);
    assert!(browser.select(&hit).is_err());
    assert!(state.assets().is_empty());
}

#[test]
fn prefab_selection_and_refresh_only_affect_browsing() {
    let tmp = static_project();
    let file = tmp.0.join("Prefabs/Pillar.prefab.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    tree_prefab(&file, 1.);
    let state = EditorState::open(&tmp.0).unwrap();
    let world = state.world().world_data();
    let mut browser = Browser::open(&state).unwrap();
    let hit = at(&browser, "Prefabs/Pillar.prefab.json");
    browser.select(&hit).unwrap();
    fs::remove_file(file).unwrap();
    fs::write(tmp.0.join("Prefabs/move.lua"), "return 1").unwrap();
    assert_eq!(browser.selected().unwrap().kind, AssetKind::Prefab);
    browser.refresh(&state).unwrap();
    assert_eq!(browser.row(0).unwrap().path, "Prefabs/move.lua");
    assert!(browser.selected().is_none());
    assert_eq!(state.world().world_data(), world);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn finding_a_missing_material_without_selection_never_repairs_project_files() {
    let tmp = material_project();
    fs::remove_file(tmp.0.join(CONCRETE)).unwrap();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(None);
    let snapshot = || {
        xgc_asset::find_files(&tmp.0, |_| true)
            .unwrap()
            .into_iter()
            .map(|p| {
                let modified = p.metadata().unwrap().modified().unwrap();
                (p.clone(), (modified, fs::read(p).unwrap()))
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let before = snapshot();
    let browser = Browser::open(&state).unwrap();
    let picker = browser.references(&mut state, Binding::Material).unwrap();
    let view = picker.selection(&state).unwrap();
    assert_eq!(view.path(), None);
    assert_eq!(view.usages().len(), 1);
    let row = view.usages()[0].clone();
    state.locate_resource(&row).unwrap();
    assert_eq!(state.focused_resource(), Some((GROUND, Binding::Material)));
    let back = state.back_to_references().unwrap();
    back.cancel(&mut state).unwrap();
    assert!(!state.can_undo() && !state.is_dirty());
    assert_eq!(snapshot(), before);
}
