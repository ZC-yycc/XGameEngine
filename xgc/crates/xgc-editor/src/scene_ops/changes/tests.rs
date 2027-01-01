//! 临时工程的两个独立编辑会话分别修改同一份场景。
use super::*;
use crate::{fixtures::static_project, Name};
use std::fs;

fn rename(state: &mut EditorState, n: u64, name: &str) {
    state
        .edit_field(
            EntityId::from_raw(n),
            Name::ID.0,
            "value",
            Value::String(name.into()),
        )
        .unwrap();
}

fn two_drafts() -> (crate::scratch::Scratch, EditorState) {
    let scratch = static_project();
    let mut local = EditorState::open(&scratch.0).unwrap();
    let mut disk = EditorState::open(&scratch.0).unwrap();
    rename(&mut local, 13, "West Deck");
    rename(&mut local, 14, "中层");
    rename(&mut disk, 13, "East Deck");
    rename(&mut disk, 22, "North Pillar");
    disk.save().unwrap();
    (scratch, local)
}

fn jump(
    changes: &mut Changes,
    state: &mut EditorState,
    field: bool,
) -> Result<Reveal, &'static str> {
    let target = changes.focus().ok_or(STALE)?;
    changes.reveal(state, target, field)
}

#[test]
fn three_versions_never_replace_a_conflicting_draft_or_write_on_read_error() {
    let (_dir, mut state) = two_drafts();
    let path = state.path().unwrap().to_owned();
    let before = state.world.world_data();
    let bytes = fs::read(&path).unwrap();
    let mut review = Changes::open(&state).unwrap();
    assert_eq!(review.disk_changed(), Some(true));
    assert_eq!(
        [Kind::Conflict, Kind::Local, Kind::Disk, Kind::Both].map(|kind| review.count(kind)),
        [1, 1, 1, 0]
    );
    let row = review.selected().unwrap();
    assert_eq!(row.field, "core.name.value");
    assert!(row.text().contains("Local  West Deck\nDisk  East Deck"));
    assert_eq!(
        jump(&mut review, &mut state, true),
        Ok(Reveal::Field(
            EntityId::from_raw(13),
            Name::ID,
            "value".into()
        ))
    );
    assert!(state.save().is_err() && state.is_dirty());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let old = review.focus().unwrap();
    fs::write(&path, b"{broken").unwrap();
    assert_eq!(review.refresh(&state), Err(READ));
    assert!(review.selected().is_none() && review.disk_changed().is_none());
    assert_eq!(fs::read(&path).unwrap(), b"{broken");
    fs::write(&path, bytes).unwrap();
    review.refresh(&state).unwrap();
    assert_eq!(review.reveal(&mut state, old, false), Err(STALE));
    assert!(review.selected().unwrap().text().contains("West Deck"));
    assert_eq!(state.world.world_data(), before);
    assert!(state.undo().unwrap() && state.undo().unwrap() && !state.can_undo());
}

#[test]
fn search_keeps_field_identity_across_kind_changes_and_never_retargets_a_missing_row() {
    let (_dir, mut local) = two_drafts();
    let mut review = Changes::open(&local).unwrap();
    let first = review.focus().unwrap();
    review.filter(Some(Kind::Disk), " pIlLaR ");
    let target = review.selected().unwrap().target.clone();
    assert_eq!(target.id, Some(EntityId::from_raw(22)));
    review.filter(None, "");
    assert_eq!(review.selected().unwrap().target, target);
    assert_eq!(review.reveal(&mut local, first, false), Err(STALE));
    rename(&mut local, 22, "North Pillar");
    review.refresh(&local).unwrap();
    assert_eq!(review.selected().unwrap().kind, Kind::Both);
    assert_eq!(review.count(Kind::Both), 1);
    fs::write(local.path().unwrap(), &local.file.as_ref().unwrap().bytes).unwrap();
    assert!(local.undo().unwrap());
    review.refresh(&local).unwrap();
    assert!(review.visible().next().is_some() && review.focus().is_none());
    assert!(!review.select(&target));
    let next = review.visible().next().unwrap().target.clone();
    assert!(review.select(&next));
    assert_eq!(review.selected().unwrap().kind, Kind::Local);
}

#[test]
fn byte_changes_pin_play_and_same_path_reopen_guard_navigation() {
    let (dir, mut local) = two_drafts();
    let other = EntityId::from_raw(22);
    local.select(Some(other));
    local.toggle_inspector_pin();
    let mut review = Changes::open(&local).unwrap();
    let path = local.path().unwrap();
    let mut bytes = fs::read(path).unwrap();
    bytes.push(b' ');
    fs::write(path, bytes).unwrap();
    assert_eq!(jump(&mut review, &mut local, false), Err(STALE));
    assert_eq!(local.selected(), Some(other));
    review.refresh(&local).unwrap();
    assert!(jump(&mut review, &mut local, true)
        .unwrap_err()
        .contains("Unlock"));
    assert_eq!(
        jump(&mut review, &mut local, false),
        Ok(Reveal::Object(EntityId::from_raw(13)))
    );
    assert_eq!(local.inspector_pin(), Some(other));
    let mut reopened = EditorState::open(&dir.0).unwrap();
    assert!(jump(&mut review, &mut reopened, false).is_err());
    assert!(review.refresh(&reopened).is_err());
    reopened.play(Default::default()).unwrap();
    assert!(Changes::open(&reopened).is_err());
    crate::fixtures::replace_game(&dir.0);
    assert!(Changes::open(&local).is_err());
}

#[test]
fn ordering_revisions_and_derived_transforms_do_not_create_authored_changes() {
    let dir = static_project();
    let local = EditorState::open(&dir.0).unwrap();
    let path = local.path().unwrap();
    let mut data = xgc_store::load_world(path).unwrap();
    data.entities.reverse();
    for entity in &mut data.entities {
        entity.revision += 1;
        entity.components.reverse();
    }
    xgc_store::save_world(path, &data).unwrap();
    let review = Changes::open(&local).unwrap();
    assert_eq!(review.disk_changed(), Some(true));
    assert!(!local.is_dirty() && review.visible().next().is_none());
    let mut changed = local.world.world_data();
    let mut derived = 0;
    for entity in &mut changed.entities {
        let pose = entity
            .components
            .iter()
            .any(|c| c.component == Transform::ID);
        for component in &mut entity.components {
            component.fields.reverse();
            if pose && component.component == GlobalTransform::ID {
                assert!(!component.fields.is_empty());
                component.fields.clear();
                derived += 1;
            }
        }
    }
    assert!(derived > 0);
    assert_eq!(authored(changed), authored(local.world.world_data()));
}

#[test]
fn structural_delete_vs_modify_is_a_conflict_and_cannot_select_a_deleted_object() {
    let (_dir, mut state) = two_drafts();
    let id = EntityId::from_raw(22);
    state.select(Some(id));
    state.delete_selected().unwrap();
    let mut review = Changes::open(&state).unwrap();
    review.filter(Some(Kind::Conflict), "#22");
    assert_eq!(review.selected().unwrap().field, "Object");
    let before = state.selected();
    assert!(jump(&mut review, &mut state, false).is_err());
    assert_eq!(state.selected(), before);
}

#[test]
fn lighting_review_is_available_in_a_standalone_scene_and_rejects_old_edits() {
    let dir = crate::scratch::Scratch::new();
    let mut state = EditorState::demo();
    assert!(Changes::open(&state).is_err());
    state.save_as(dir.0.join("test.json")).unwrap();
    let mut env = state.world.environment().clone();
    env.ambient = [0.31, 0.42, 0.53];
    state.world_mut().unwrap().set_environment(env);
    let mut review = Changes::open(&state).unwrap();
    assert_eq!(review.count(Kind::Local), 1);
    assert_eq!(jump(&mut review, &mut state, false), Ok(Reveal::Lighting));
    state.spawn_entity("Other").unwrap();
    assert_eq!(jump(&mut review, &mut state, false), Err(STALE));
}

#[test]
fn material_snapshot_field_order_preserves_override_flags() {
    let dir = static_project();
    let local = EditorState::open(&dir.0).unwrap();
    let path = local.path().unwrap();
    let mut data = xgc_store::load_world(path).unwrap();
    for component in data.entities.iter_mut().flat_map(|e| &mut e.components) {
        component.fields.reverse();
    }
    xgc_store::save_world(path, &data).unwrap();
    let review = Changes::open(&local).unwrap();
    let reopened = EditorState::open(&dir.0).unwrap();
    for raw in 13..=15 {
        let id = EntityId::from_raw(raw);
        for state in [&local, &reopened] {
            let world = state.world();
            let key = world.key(id).unwrap();
            let material = world.get::<xgc_world::Material>(key).unwrap();
            assert!(!material.metallic_override, "{id}");
        }
    }
    assert!(
        review.visible().next().is_none()
            && authored(reopened.world.world_data()) == authored(local.world.world_data()),
        "{:?}",
        review.visible().take(5).map(Row::text).collect::<Vec<_>>()
    );
}
