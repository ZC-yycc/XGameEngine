use super::*;
use crate::{
    fixtures::{plugins::*, project::INSTANCE_ID, static_project},
    scratch::Scratch,
};
use xgc_reflect::Value;

#[test]
fn missing_candidate_never_retargets_the_first_entry_or_loses_a_json_suffix() {
    let dir = static_project();
    let root = dir.0.join("Plugins");
    fs::create_dir(&root).unwrap();
    let first = root.join("z.json.json");
    fs::write(&first, SCHEMA).unwrap();
    let state = EditorState::open(&dir.0).unwrap();
    let mut catalog = Catalog::open(&state).unwrap();
    let target = Entry::Candidate {
        metadata: "Plugins/z.json.json".into(),
        library: "Plugins/z.json.dll".into(),
    };
    assert_eq!(catalog.selected(), Ok(&target));
    fs::write(root.join("a.json"), SCHEMA).unwrap();
    catalog.rescan(&state).unwrap();
    assert_eq!(catalog.entries().len(), 2);
    assert_eq!(catalog.selected(), Ok(&target));
    fs::remove_file(&first).unwrap();
    catalog.rescan(&state).unwrap();
    assert_eq!(catalog.selected(), Err(MISSING));
    assert_eq!(catalog.select(&target), Err(MISSING));
    let next = catalog.entries()[0].clone();
    catalog.select(&next).unwrap();
    assert!(catalog.inspect_registered(&state).is_err());
    assert!(!root.join("z.json.dll").exists());
}

#[test]
fn registered_target_survives_new_candidates_but_not_replacement_or_reopen() {
    let dir = Scratch::new();
    let root = dir.0.join("registered");
    write_project(&root);
    let state = EditorState::open(&root).unwrap();
    let mut catalog = Catalog::open(&state).unwrap();
    let registered = catalog.selected().unwrap().clone();
    let folder = root.join("Plugins");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("behaviors.json"), SCHEMA).unwrap();
    let before = plugin_sources(&root);
    catalog.rescan(&state).unwrap();
    assert_eq!(catalog.selected(), Ok(&registered));
    let report = catalog.inspect_registered(&state).unwrap();
    assert_eq!(report.imports, "Direct imports unavailable");
    assert_eq!(report.name, "behaviors-demo");
    assert!(plugin_sources(&root) == before);
    fs::write(root.join(LIBRARY), b"changed").unwrap();
    assert!(catalog.inspect_registered(&state).is_err());
    fs::write(root.join(LIBRARY), AN_INVALID_LIBRARY).unwrap();
    assert!(catalog.inspect_registered(&state).is_ok());
    let other = EditorState::open(&root).unwrap();
    assert!(catalog.inspect_registered(&other).is_err());
    crate::fixtures::replace_game(&root);
    assert!(catalog.rescan(&state).is_err());
    assert!(catalog.entries().is_empty() && catalog.selected().is_err());
}

#[test]
fn draft_entity_and_world_history_follow_component_ownership_across_undo_redo() {
    let dir = Scratch::new();
    let root = dir.0.join("references");
    write_project(&root);
    prepend_other(&root);
    let mut state = EditorState::open(&root).unwrap();
    let mut catalog = Catalog::open(&state).unwrap();
    let items = catalog.entries().to_vec();
    assert!(catalog.selected().is_err());
    catalog.select(&items[0]).unwrap();
    assert!(catalog
        .inspect_registered(&state)
        .unwrap()
        .references
        .is_empty());
    catalog.select(&items[1]).unwrap();
    let check = |state: &EditorState, expected: &[Source]| {
        let uses = catalog.inspect_registered(state).unwrap().references;
        assert!(uses
            .iter()
            .all(|u| u.id == INSTANCE_ID && u.component == SPINNER));
        assert_eq!(uses.iter().map(|u| u.source).collect::<Vec<_>>(), expected);
    };
    check(&state, &[Source::Draft]);
    let field = state.component_registry().get(SPINNER).unwrap().fields[0]
        .name
        .clone();
    state
        .edit_field(INSTANCE_ID, SPINNER.0, &field, Value::F64(2.))
        .unwrap();
    check(&state, &[Source::Draft, Source::Undo]);
    assert!(state.undo().unwrap());
    check(&state, &[Source::Draft, Source::Redo]);
    assert!(state.redo().unwrap());
    state.checkpoint();
    state.remove_component(INSTANCE_ID, SPINNER.0).unwrap();
    check(&state, &[Source::Undo]);
    assert!(state.undo().unwrap());
    check(&state, &[Source::Draft, Source::Undo]);
}
