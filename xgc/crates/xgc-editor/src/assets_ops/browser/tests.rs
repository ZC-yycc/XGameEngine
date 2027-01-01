mod scan;

use super::*;
use crate::{
    fixtures::{
        resources::{material_project, BLUE, GROUND},
        static_project,
    },
    scratch::Scratch,
};
use std::fs;

const CONCRETE: &str = "Resources/Concrete.mat";
const BLUE_PATH: &str = "Resources/BlueGloss.mat";

fn materials() -> (Scratch, EditorState, Browser) {
    let tmp = material_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(GROUND));
    let browser = Browser::open(&state).unwrap();
    (tmp, state, browser)
}

#[test]
fn refresh_keeps_the_filter_without_binding_the_old_index_to_a_different_file() {
    let (tmp, mut state, mut browser) = materials();
    let original = state.material(GROUND).unwrap().asset.clone();
    let field = FieldTarget::capture(&state, Binding::Material, GROUND);
    browser.filter("concrete", BTreeSet::new());
    let old = browser.hit(0).unwrap();
    assert_eq!(browser.target(&old).unwrap().path, CONCRETE);
    fs::copy(tmp.0.join(CONCRETE), tmp.0.join("Resources/A.mat")).unwrap();
    browser.refresh(&state).unwrap();
    assert!(browser.drop_on(&mut state, &old, &field).is_err());
    assert_eq!(browser.count(), 1);
    let current = browser.hit(0).unwrap();
    assert_eq!(browser.target(&current).unwrap().path, CONCRETE);
    browser.drop_on(&mut state, &current, &field).unwrap();
    assert_eq!(state.material(GROUND).unwrap().asset, original);
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn path_search_trims_and_folds_case_like_the_resource_picker() {
    let (_tmp, _state, mut browser) = materials();
    browser.filter("  cONCReTe  ", BTreeSet::new());
    assert_eq!(browser.query(), "  cONCReTe  ");
    assert_eq!(browser.count(), 1);
    assert_eq!(browser.row(0).unwrap().path, CONCRETE);
}

#[test]
fn a_hidden_asset_cannot_be_dropped_or_used_for_references() {
    let (_tmp, mut state, mut browser) = materials();
    let field = FieldTarget::capture(&state, Binding::Material, GROUND);
    let old = browser.hit(browser.position(BLUE_PATH).unwrap()).unwrap();
    browser.select(&old).unwrap();
    browser.remember_scroll(351.);
    browser.filter("Concrete", BTreeSet::new());
    browser.remember_scroll(0.);
    assert!(browser.selected().is_none());
    assert!(browser.drop_on(&mut state, &old, &field).is_err());
    let picker = browser.references(&mut state, Binding::Material).unwrap();
    assert_eq!(picker.selection(&state).unwrap().path(), None);
    picker.cancel(&mut state).unwrap();
    assert_eq!(
        browser.filter("", BTreeSet::new()),
        Some(Scroll::Offset(351.))
    );
    assert_eq!(browser.selected().unwrap().path, BLUE_PATH);
    assert!(browser.drop_on(&mut state, &old, &field).is_err());
    assert!(!state.can_undo() && !state.is_dirty());
    let before = state.material(GROUND).unwrap().clone();
    let hit = browser.hit(browser.position(BLUE_PATH).unwrap()).unwrap();
    browser.drop_on(&mut state, &hit, &field).unwrap();
    assert_eq!(state.material(GROUND).unwrap().asset, BLUE);
    assert!(browser.drop_on(&mut state, &hit, &field).is_err());
    assert!(state.undo().unwrap());
    assert_eq!(*state.material(GROUND).unwrap(), before);
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn scan_counts_follow_explicit_refresh_and_removed_selection_stays_cleared() {
    let tmp = static_project();
    let scripts = tmp.0.join("Scripts");
    fs::create_dir_all(&scripts).unwrap();
    let first = scripts.join("one.lua");
    fs::write(&first, "return 1").unwrap();
    let state = EditorState::open(&tmp.0).unwrap();
    let mut browser = Browser::open(&state).unwrap();
    let hit = browser.hit(0).unwrap();
    browser.select(&hit).unwrap();
    fs::write(scripts.join("two.lua"), "return 2").unwrap();
    assert_eq!((browser.count(), browser.total()), (1, 1));
    browser.refresh(&state).unwrap();
    assert_eq!((browser.count(), browser.total()), (2, 2));
    assert!(browser.select(&hit).is_err());
    assert_eq!(browser.selected().unwrap().path, "Scripts/one.lua");
    fs::remove_file(&first).unwrap();
    browser.refresh(&state).unwrap();
    fs::write(&first, "return 3").unwrap();
    browser.refresh(&state).unwrap();
    assert!(browser.selected().is_none());
    assert!(!state.is_dirty() && !state.can_undo());
}

use crate::fixtures::{
    resources::{audio_project, script_project, BEEP, END, JUMP, NEW, SPIN, START},
    SPINNER,
};

fn at(browser: &Browser, path: &str) -> Hit {
    browser
        .hit(
            browser
                .position(path)
                .unwrap_or_else(|| panic!("索引里缺少 {path}")),
        )
        .unwrap()
}

#[test]
fn folder_history_and_context_actions_keep_the_path_that_was_clicked() {
    let tmp = static_project();
    for name in ["Scripts/A/AI", "Scripts/B/AI", "Scripts/BB"] {
        let folder = tmp.0.join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Kit.lua"), "return 1").unwrap();
    }
    let state = EditorState::open(&tmp.0).unwrap();
    let mut browser = Browser::open(&state).unwrap();
    let a = "Scripts/A/AI/Kit.lua";
    let b = "Scripts/B/AI/Kit.lua";
    let first = at(&browser, a);
    let second = at(&browser, b);
    browser.select(&first).unwrap();
    assert_eq!(browser.target(&second).unwrap().path, b);
    assert_eq!(browser.selected().unwrap().path, a);
    assert_eq!(browser.suffix(first.row), Some("A/AI"));
    assert_eq!(browser.suffix(second.row), Some("B/AI"));
    assert_eq!(browser.show_folder(&second), Ok(Scroll::Reveal(0)));
    assert_eq!(browser.folder(), "Scripts/B/AI");
    assert!(browser.toggle_favorite(&state).unwrap());
    assert_eq!(browser.selected().unwrap().path, b);
    assert!(!browser.visit("Scripts/.."));
    assert!(browser.navigate(false));
    assert_eq!(browser.count(), 3);
    assert!(browser.navigate(true));
    assert_eq!(browser.count(), 1);
    assert_eq!(browser.suffix(0), Some("B/AI"));
    assert!(browser.visit("Scripts/B"));
    assert_eq!(browser.count(), 1);
    assert!(browser.target(&first).is_err());
    fs::remove_file(tmp.0.join(b)).unwrap();
    fs::remove_dir(tmp.0.join("Scripts/B/AI")).unwrap();
    fs::remove_dir(tmp.0.join("Scripts/B")).unwrap();
    browser.refresh(&state).unwrap();
    assert_eq!(browser.folder(), "");
    assert_eq!(browser.count(), 2);
    assert!(!browser.navigate(false) && !browser.navigate(true));
    assert_eq!(browser.favorites().count(), 0);
    assert!(browser.selected().is_none());
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn type_union_filters_selection_and_a_temporary_location_restores_it() {
    let tmp = static_project();
    let dir = tmp.0.join("Resources");
    fs::create_dir_all(&dir).unwrap();
    for name in ["Kit.lua", "Ground.mat", "box.glb"] {
        fs::write(dir.join(name), "test").unwrap();
    }
    let state = EditorState::open(&tmp.0).unwrap();
    let mut browser = Browser::open(&state).unwrap();
    let kit = "Resources/Kit.lua";
    let ground = "Resources/Ground.mat";
    let hit = at(&browser, kit);
    browser.select(&hit).unwrap();
    let kinds = BTreeSet::from([AssetKind::Material, AssetKind::Model]);
    browser.filter("", kinds.clone());
    assert_eq!((browser.count(), browser.total()), (2, 3));
    assert!(browser.selected().is_none());
    assert!(browser.select(&hit).is_err());
    browser.filter("Ground", kinds.clone());
    let filtered = at(&browser, ground);
    browser.select(&filtered).unwrap();
    browser.reveal_source(&state, Source::File(kit)).unwrap();
    assert_eq!(browser.count(), 1);
    assert_eq!(browser.selected().unwrap().path, kit);
    assert!(!browser.visit("Resources"));
    assert!(browser.filter("", BTreeSet::new()).is_none());
    browser.leave_source();
    assert!(browser.target(&filtered).is_err());
    assert_eq!(browser.query(), "Ground");
    assert_eq!(browser.kinds(), &kinds);
    assert_eq!(browser.selected().unwrap().path, ground);
    fs::remove_file(tmp.0.join(kit)).unwrap();
    assert!(
        browser.reveal_source(&state, Source::File(kit)).is_err(),
        "Deleted source was still revealed"
    );
    assert!(browser
        .reveal_source(&state, Source::File("../missing"))
        .is_err());
    assert_eq!(browser.selected().unwrap().path, ground);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn tail_selection_is_revealed_and_moving_the_asset_requires_a_fresh_hit() {
    let tmp = material_project();
    let dir = tmp.0.join("Resources");
    let nested = dir.join("nested");
    fs::create_dir_all(&nested).unwrap();
    for i in 0..2010 {
        fs::write(dir.join(format!("{i:04}.txt")), []).unwrap();
    }
    let mut state = EditorState::open(&tmp.0).unwrap();
    let mut browser = Browser::open(&state).unwrap();
    assert_eq!(browser.total(), 2013);
    fs::write(dir.join("zz.lua"), "return 1").unwrap();
    browser.refresh(&state).unwrap();
    assert_eq!(browser.total(), 2014);
    assert_eq!(browser.row(2013).unwrap().path, "Resources/zz.lua");
    browser.filter("bLUEgLOSS", BTreeSet::new());
    let pick = at(&browser, BLUE_PATH);
    browser.select(&pick).unwrap();
    assert_eq!(
        browser.filter("", BTreeSet::new()),
        Some(Scroll::Reveal(2010))
    );
    let old = at(&browser, BLUE_PATH);
    assert_eq!(browser.target(&old).unwrap().path, BLUE_PATH);
    for suffix in ["", ".meta"] {
        let file = format!("BlueGloss.mat{suffix}");
        fs::rename(dir.join(&file), nested.join(&file)).unwrap();
    }
    browser.refresh(&state).unwrap();
    assert!(browser.selected().is_none() && browser.select(&old).is_err());
    let path = "Resources/nested/BlueGloss.mat";
    assert_eq!(
        browser.index.library.resolve(Binding::Material, BLUE),
        Some(path)
    );
    assert!(browser.index.library.reference(BLUE_PATH).is_err());
    let new = at(&browser, path);
    browser.select(&new).unwrap();
    let picker = browser.references(&mut state, Binding::Material).unwrap();
    assert_eq!(picker.selection(&state).unwrap().path(), Some(path));
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn dropped_audio_uses_only_the_filtered_clip_and_rejects_bad_inputs() {
    let tmp = audio_project(BEEP);
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(SPINNER));
    let mut browser = Browser::open(&state).unwrap();
    let field = FieldTarget::capture(&state, Binding::Audio, SPINNER);
    for path in [
        "Scripts/fx.lua",
        "Resources/Bad.wav",
        "Resources/Unsupported.ogg",
    ] {
        let hit = at(&browser, path);
        assert!(browser.drop_on(&mut state, &hit, &field).is_err());
        assert!(!state.can_undo() && !state.is_dirty());
    }
    browser.filter("click.wav", BTreeSet::new());
    let clip = at(&browser, NEW);
    browser.drop_on(&mut state, &clip, &field).unwrap();
    assert_eq!(Binding::Audio.current(&state, SPINNER), Some(NEW));
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(Binding::Audio.current(&state, SPINNER), Some(BEEP));
}

#[test]
fn drop_checks_script_kind_and_syntax_before_appending_or_replacing() {
    let tmp = script_project(&[SPIN, END]);
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(SPINNER));
    let browser = Browser::open(&state).unwrap();
    let drop = |state: &mut EditorState, path, index| {
        let hit = at(&browser, path);
        let field = FieldTarget::capture(state, Binding::Script(index), SPINNER);
        browser.drop_on(state, &hit, &field)
    };
    assert!(drop(&mut state, "Scripts/wrong.mat", Some(0))
        .unwrap_err()
        .contains("paths[0]"));
    assert!(drop(&mut state, "Scripts/bad.lua", None).is_err());
    assert!(!state.can_undo() && !state.is_dirty());
    drop(&mut state, "Scripts/Jumper.lua", None).unwrap();
    assert_eq!(
        Binding::Script(Some(2)).current(&state, SPINNER),
        Some(JUMP)
    );
    drop(&mut state, START, Some(1)).unwrap();
    assert_eq!(
        Binding::Script(Some(1)).current(&state, SPINNER),
        Some(START)
    );
    assert!(state.undo().unwrap());
    assert_eq!(Binding::Script(Some(1)).current(&state, SPINNER), Some(END));
    assert_eq!(
        Binding::Script(Some(2)).current(&state, SPINNER),
        Some(JUMP)
    );
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(
        Binding::Script(Some(0)).current(&state, SPINNER),
        Some(SPIN)
    );
}

#[test]
fn reopened_project_and_changed_metadata_reject_stale_drops() {
    let (tmp, mut state, mut browser) = materials();
    let hit = at(&browser, BLUE_PATH);
    let field = FieldTarget::capture(&state, Binding::Material, GROUND);
    let wrong = at(&browser, "Resources/wrong.lua");
    assert!(browser
        .drop_on(&mut state, &wrong, &field)
        .unwrap_err()
        .contains(".mat"));
    let mut reopened = EditorState::open(&tmp.0).unwrap();
    reopened.select(Some(GROUND));
    let fresh = FieldTarget::capture(&reopened, Binding::Material, GROUND);
    assert!(browser.drop_on(&mut reopened, &hit, &fresh).is_err());
    assert!(browser
        .references(&mut reopened, Binding::Material)
        .is_err());
    assert!(browser.refresh(&reopened).is_err());
    assert!(!reopened.is_dirty() && !reopened.can_undo());
    fs::remove_file(tmp.0.join(format!("{BLUE_PATH}.meta"))).unwrap();
    assert!(browser.drop_on(&mut state, &hit, &field).is_err());
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn refresh_does_not_select_a_replacement_asset_at_the_same_path() {
    let (tmp, mut state, mut browser) = materials();
    let hit = at(&browser, BLUE_PATH);
    browser.select(&hit).unwrap();
    let meta = tmp.0.join(format!("{BLUE_PATH}.meta"));
    let mut text = fs::read_to_string(&meta).unwrap();
    text = text.replace(
        BLUE.trim_start_matches("guid://"),
        "ed32d13ada14db6b9c974718e3063429",
    );
    fs::write(meta, text).unwrap();
    browser.refresh(&state).unwrap();
    assert_eq!(
        browser.index.library.reference(BLUE_PATH).unwrap(),
        "guid://ed32d13ada14db6b9c974718e3063429"
    );
    assert!(browser.selected().is_none());
    let picker = browser.references(&mut state, Binding::Material).unwrap();
    assert_eq!(picker.selection(&state).unwrap().path(), None);
    assert!(!state.is_dirty() && !state.can_undo());
}
