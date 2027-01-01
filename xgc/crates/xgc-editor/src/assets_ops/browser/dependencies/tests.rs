use super::*;
use crate::{
    fixtures::{
        resources::{audio_project, material_project, BEEP, GROUND, OLD},
        static_project,
    },
    scratch::Scratch,
};

const MODEL: &str = "Resources/Unit.gltf";
const BUFFER: &str = "Resources/mesh.bin";
const DRIVER: &str = "Scripts/Driver.lua";

fn hit(browser: &Browser, path: &str) -> Hit {
    browser.hit(browser.position(path).unwrap()).unwrap()
}

fn open(dir: &Scratch, path: &str) -> (EditorState, Browser, Session) {
    let state = EditorState::open(&dir.0).unwrap();
    let browser = Browser::open(&state).unwrap();
    let session = browser.dependencies(&state, &hit(&browser, path)).unwrap();
    (state, browser, session)
}

fn write(dir: &Scratch, path: &str, bytes: &[u8]) {
    let file = dir.0.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, bytes).unwrap();
}

fn snapshot(root: &Path) -> Vec<(std::path::PathBuf, std::time::SystemTime, Vec<u8>)> {
    let mut files = xgc_asset::find_files(root, |_| true).unwrap();
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let time = fs::metadata(&p).unwrap().modified().unwrap();
            let data = fs::read(&p).unwrap();
            (p, time, data)
        })
        .collect()
}

#[test]
fn links_model_rejects_escaping_paths_and_rechecks_removed_input() {
    let dir = static_project();
    write(&dir, MODEL, br#"{"buffers":[{"uri":"../../outside.bin"}]}"#);
    let (state, _, mut session) = open(&dir, MODEL);
    let view = session.view(&state).unwrap();
    assert!(view.inputs.is_empty());
    assert!(session
        .report(&state)
        .unwrap()
        .contains("Invalid glTF document or external path"));
    write(&dir, BUFFER, b"input");
    write(&dir, MODEL, br#"{"buffers":[{"uri":"mesh.bin"},{"uri":"mesh.bin"},{"uri":"data:application/octet-stream;base64,AQ=="}]}"#);
    session.rescan(&state).unwrap();
    let view = session.view(&state).unwrap();
    assert_eq!(view.inputs.len(), 1);
    assert_eq!(view.inputs[0].path, BUFFER);
    let delayed = view.destination(Side::Inputs, 0).unwrap();
    session.rescan(&state).unwrap();
    assert!(session.follow(&state, delayed).is_err());
    let input = session
        .view(&state)
        .unwrap()
        .destination(Side::Inputs, 0)
        .unwrap();
    session.follow(&state, input).unwrap();
    assert_eq!(session.view(&state).unwrap().path, BUFFER);
    fs::remove_file(dir.0.join(BUFFER)).unwrap();
    session.rescan(&state).unwrap();
    let contents = session.report(&state).unwrap();
    assert!(contents.contains("File no longer indexed") && contents.contains("Used by 1"));
    let view = session.view(&state).unwrap();
    assert!(!view.indexed && !view.has_references());
    assert_eq!(view.users[0].path, MODEL);
    session.navigate(&state, false).unwrap();
    assert!(session
        .report(&state)
        .unwrap()
        .contains("Missing   Resources/mesh.bin"));
    assert!(session
        .view(&state)
        .unwrap()
        .destination(Side::Inputs, 0)
        .is_none());
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn links_model_separates_unindexed_files_from_hidden_or_missing_paths() {
    let dir = static_project();
    write(
        &dir,
        MODEL,
        br#"{"images":[{"uri":"../Loose.png"},{"uri":"../.hidden/pixel.png"},{"uri":"gone.png"}]}"#,
    );
    write(&dir, "Loose.png", b"unindexed");
    write(&dir, ".hidden/pixel.png", b"hidden");
    let (state, _, session) = open(&dir, MODEL);
    let rows = &session.view(&state).unwrap().inputs;
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows.iter().filter(|r| r.status == Status::Missing).count(),
        2
    );
    let loose = rows.iter().find(|r| r.path == "Loose.png").unwrap();
    assert_eq!(loose.status, Status::OutsideFolders);
    assert!((0..rows.len()).all(|i| session
        .view(&state)
        .unwrap()
        .destination(Side::Inputs, i)
        .is_none()));
}

#[test]
fn links_script_missing_literal_refresh_and_return_are_read_only() {
    let dir = static_project();
    let tree = "Resources/nested/Tree.mat";
    write(
        &dir,
        DRIVER,
        br#"local material = 'Resources/nested/Tree.mat'
local runtime = 'Resources/' .. name .. '.wav'
-- "Resources/Comment.mat"
error("must not execute")
"#,
    );
    let (state, _, mut session) = open(&dir, DRIVER);
    let before = state.world().world_data();
    let report = session.report(&state).unwrap();
    assert!(report.contains("Missing   Resources/nested/Tree.mat"));
    assert!(report.contains(LIMITS) && report.contains(SCOPE));
    assert!(!report.contains("Comment.mat"));
    write(&dir, tree, b"test");
    let disk = snapshot(&dir.0);
    assert_eq!(session.report(&state).unwrap(), report);
    session.rescan(&state).unwrap();
    let view = session.view(&state).unwrap();
    assert_eq!(view.inputs.len(), 1);
    let link = view.destination(Side::Inputs, 0).unwrap();
    session.follow(&state, link).unwrap();
    assert_eq!(session.view(&state).unwrap().path, tree);
    assert_eq!(session.view(&state).unwrap().users.len(), 1);
    assert!(session.can_navigate(false));
    session.navigate(&state, false).unwrap();
    assert!(session.can_navigate(true));
    assert!(session.report(&state).unwrap().contains("Uses 1"));
    session.navigate(&state, true).unwrap();
    assert!(session.report(&state).unwrap().contains("Used by 1"));
    assert_eq!(state.world().world_data(), before);
    assert!(snapshot(&dir.0) == disk);
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn links_script_resolves_audio_in_current_project_order_and_reports_invalid_sources() {
    let dir = audio_project(BEEP);
    let earlier = "Library/Beep.wav";
    write(&dir, DRIVER, b"return 'Beep.wav'");
    write(&dir, "Scripts/invalid.lua", &[255]);
    let (state, _, mut session) = open(&dir, DRIVER);
    assert_eq!(session.view(&state).unwrap().inputs[0].path, OLD);
    assert!(session
        .report(&state)
        .unwrap()
        .contains("Script is not UTF-8"));
    fs::copy(dir.0.join(OLD), dir.0.join(earlier)).unwrap();
    session.rescan(&state).unwrap();
    assert_eq!(session.view(&state).unwrap().inputs[0].path, earlier);
    assert_eq!(
        Binding::Audio.current(&state, crate::fixtures::SPINNER),
        Some(BEEP)
    );
}

#[test]
fn links_context_uses_the_clicked_path_without_replacing_selection_or_history() {
    let dir = static_project();
    let other = "Scripts/nested/Driver.lua";
    write(&dir, DRIVER, b"return 'Resources/A.mat'");
    write(&dir, other, b"return 'Resources/B.mat'");
    let state = EditorState::open(&dir.0).unwrap();
    let mut browser = Browser::open(&state).unwrap();
    browser.select(&hit(&browser, DRIVER)).unwrap();
    let clicked = hit(&browser, other);
    let mut session = browser.dependencies(&state, &clicked).unwrap();
    assert_eq!(session.view(&state).unwrap().path, other);
    assert_eq!(
        session.view(&state).unwrap().inputs[0].path,
        "Resources/B.mat"
    );
    assert_eq!(browser.selected().unwrap().path, DRIVER);
    session.use_selection(&state, &browser).unwrap();
    assert_eq!(session.view(&state).unwrap().path, DRIVER);
    session.navigate(&state, false).unwrap();
    assert_eq!(session.view(&state).unwrap().path, other);
    browser.filter("No matches", BTreeSet::new());
    assert!(session.use_selection(&state, &browser).is_err());
    assert!(session.can_navigate(true));
    assert!(browser.dependencies(&state, &clicked).is_err());
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn links_context_rejects_old_scene_play_and_stale_reports_after_undo() {
    let dir = material_project();
    let concrete = "Resources/Concrete.mat";
    let (mut state, browser, mut session) = open(&dir, concrete);
    let before = state.world().world_data();
    assert!(session.report(&state).unwrap().contains("#12 Ground"));
    state.select(Some(GROUND));
    let (library, files) = state.resource_index().unwrap();
    let field =
        crate::resource_ops::selection::FieldTarget::capture(&state, Binding::Material, GROUND);
    let picker = Picker::open(
        &mut state,
        &library,
        &files,
        Target::Bind(field),
        Some(concrete),
    )
    .unwrap();
    picker.clear(&mut state).unwrap();
    session.rescan(&state).unwrap();
    assert!(session.view(&state).unwrap().users.is_empty());
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(session.report(&state).is_err());
    assert!(session.references(&mut state).is_err());
    session.rescan(&state).unwrap();
    assert!(session.report(&state).unwrap().contains("#12 Ground"));
    let mut reopened = EditorState::open(&dir.0).unwrap();
    assert!(session.rescan(&reopened).is_err());
    assert!(session.references(&mut reopened).is_err());
    assert!(session.view(&reopened).is_err());
    state.play(Default::default()).unwrap();
    assert!(session.view(&state).is_err());
    assert!(session.report(&state).is_err());
    assert!(session.rescan(&state).is_err());
    assert!(browser
        .dependencies(&state, &hit(&browser, concrete))
        .is_err());
    state.stop();
    assert!(session.report(&state).is_err());
    session.rescan(&state).unwrap();
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn links_context_rechecks_metadata_before_opening_references() {
    let dir = material_project();
    let file = "Resources/BlueGloss.mat";
    let (mut state, browser, mut session) = open(&dir, file);
    fs::remove_file(dir.0.join(format!("{file}.meta"))).unwrap();
    assert!(session.references(&mut state).is_err());
    assert!(browser.dependencies(&state, &hit(&browser, file)).is_err());
    assert!(state.resource_selection().is_none());
    session.rescan(&state).unwrap();
    let picker = session.references(&mut state).unwrap();
    assert!(matches!(
        picker.selection(&state).unwrap().target(),
        Target::References(Binding::Material)
    ));
    assert!(picker.clear(&mut state).is_err());
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn links_context_failed_rescan_cannot_export_a_previous_project_snapshot() {
    let dir = static_project();
    write(&dir, BUFFER, b"mesh");
    write(&dir, MODEL, br#"{"buffers":[{"uri":"mesh.bin"}]}"#);
    let (state, _, mut session) = open(&dir, MODEL);
    let previous = session
        .view(&state)
        .unwrap()
        .destination(Side::Inputs, 0)
        .unwrap();
    let manifest = dir.0.join("project.xgc");
    let original = fs::read(&manifest).unwrap();
    let mut settings = xgc_store::load_project(&manifest).unwrap();
    settings.search_paths.push("Other".into());
    xgc_store::save_project(&manifest, &settings).unwrap();
    assert!(session.rescan(&state).is_err());
    assert!(
        session.report(&state).is_err(),
        "Failed scan kept an exportable report"
    );
    fs::write(&manifest, original).unwrap();
    assert!(session.follow(&state, previous).is_err());
    session.rescan(&state).unwrap();
    assert!(session.report(&state).unwrap().contains(BUFFER));
}

#[test]
#[ignore = "需要 XGC_SAVE_PROJECT 指向准备完毕的原生 XGame"]
fn links_fox_inputs_reverse_users_and_references_keep_the_project_read_only() {
    use crate::resource_ops::selection::Visit;
    use xgc_base::EntityId;
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let disk = snapshot(&root);
    let mut state = EditorState::load(&root, false).unwrap();
    let before = state.world().world_data();
    const FOX: &str = "Resources/Fox.gltf";
    const DATA: &str = "Resources/Fox.bin";
    const TEXTURE: &str = "Resources/Texture.png";
    let mut browser = Browser::open(&state).unwrap();
    browser.filter("fox.gl", BTreeSet::new());
    let selected = hit(&browser, FOX);
    browser.select(&selected).unwrap();
    let mut session = browser.dependencies(&state, &selected).unwrap();
    let view = session.view(&state).unwrap();
    assert!(view.issues.is_empty(), "{:?}", view.issues);
    assert_eq!(
        view.inputs
            .iter()
            .map(|item| item.path.as_str())
            .collect::<Vec<_>>(),
        [DATA, TEXTURE]
    );
    assert!(view
        .inputs
        .iter()
        .all(|item| item.status == Status::Indexed));
    assert!(view
        .users
        .iter()
        .any(|item| item.path == "scenes/showcase.json"
            && item.status == Status::SceneField
            && item.detail.contains("#25 Fox")
            && item.detail.contains(&Binding::Model.qualified())));
    assert!(view.has_references());
    let buffer = view.destination(Side::Inputs, 0).unwrap();
    session.follow(&state, buffer).unwrap();
    let view = session.view(&state).unwrap();
    assert_eq!(view.path, DATA);
    assert_eq!(view.users.len(), 1);
    assert_eq!(view.users[0].path, FOX);
    assert!(!view.has_references() && session.references(&mut state).is_err());
    session.navigate(&state, false).unwrap();
    let image = session
        .view(&state)
        .unwrap()
        .destination(Side::Inputs, 1)
        .unwrap();
    session.follow(&state, image).unwrap();
    assert!(!session.can_navigate(true));
    let view = session.view(&state).unwrap();
    assert_eq!(view.path, TEXTURE);
    let user = view.users.iter().position(|item| item.path == FOX).unwrap();
    let reverse = view.destination(Side::Users, user).unwrap();
    session.follow(&state, reverse).unwrap();
    assert_eq!(session.view(&state).unwrap().path, FOX);
    let picker = session.references(&mut state).unwrap();
    let view = picker.selection(&state).unwrap();
    assert_eq!(view.path(), Some(FOX));
    assert!(matches!(view.target(), Target::References(Binding::Model)));
    let id = EntityId::from_raw(25);
    let row = view
        .usages()
        .iter()
        .find(|row| row.entity == id && row.source == "scenes/showcase.json")
        .unwrap()
        .clone();
    assert!(matches!(state.locate_resource(&row), Ok(Visit::Located)));
    assert_eq!(state.focused_resource(), Some((id, Binding::Model)));
    let restored = state.back_to_references().unwrap();
    assert_eq!(restored.selection(&state).unwrap().path(), Some(FOX));
    assert_eq!(browser.query(), "fox.gl");
    assert_eq!(browser.selected().unwrap().path, FOX);
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && !state.can_undo());
    assert!(snapshot(&root) == disk);
    eprintln!("Fox #25   {FOX}   {DATA}   {TEXTURE}");
}
