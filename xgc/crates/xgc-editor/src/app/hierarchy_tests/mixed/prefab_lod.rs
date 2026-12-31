//! 实例与来源顺序不同，按另一列的精确值核对，确认前再检查来源。
use super::{id, slots::fixture};
use xgc_world::{Component, LodGroup, LodLevel};
const CUBE: &str = "builtin://cube";
const BALL: &str = "builtin://sphere";
const PLANE: &str = "builtin://plane";
const SOURCE: [(&str, f32); 2] = [(BALL, 24.), (CUBE, 8.)];
fn levels(rows: &[(&str, f32)]) -> LodGroup {
    LodGroup {
        levels: rows
            .iter()
            .map(|&(model, max_distance)| LodLevel {
                model: model.into(),
                max_distance,
            })
            .collect(),
    }
}
#[test]
fn prefab_lod_distance_and_model_survive_reorder_save_and_undo() {
    let local = levels(&[(CUBE, 3.25), (BALL, 24.)]);
    let second = levels(&[(PLANE, 8.), (BALL, 24.)]);
    let source = levels(&SOURCE);
    let (tmp, mut ui) = fixture([local, second], [source.clone(), source]);
    let state = &mut ui.app.state;
    let before = state.world().world_data();
    let raw = std::fs::read(tmp.0.join("Prefabs/Pillar.prefab.json")).unwrap();
    state
        .revert_prefab_field(id(23), LodGroup::ID.0, "levels[0].max_distance")
        .unwrap();
    state
        .revert_prefab_field(id(24), LodGroup::ID.0, "levels[0].model")
        .unwrap();
    let verify = |s: &super::EditorState| {
        for n in [23, 24] {
            let w = s.world();
            assert_eq!(
                w.get::<LodGroup>(w.key(id(n)).unwrap()).unwrap(),
                &levels(&[(CUBE, 8.), (BALL, 24.)])
            );
        }
    };
    verify(state);
    state.save().unwrap();
    verify(&super::EditorState::open(&tmp.0).unwrap());
    assert!(state.undo().unwrap() && state.undo().unwrap() && state.world().world_data() == before);
    assert!(state.redo().unwrap() && state.redo().unwrap());
    verify(state);
    assert_eq!(
        raw,
        std::fs::read(tmp.0.join("Prefabs/Pillar.prefab.json")).unwrap()
    );
}
#[test]
fn prefab_lod_group_reverts_separate_indices_in_one_action() {
    let local = levels(&[(CUBE, 3.25), (BALL, 24.)]);
    let other = levels(&[(BALL, 24.), (CUBE, 4.)]);
    let (_tmp, mut ui) = fixture(
        [local, other],
        [levels(&SOURCE), levels(&[(CUBE, 6.), (BALL, 24.)])],
    );
    let state = &mut ui.app.state;
    let before = state.world().world_data();
    let review = state
        .prefab_field_plan(&[id(23), id(24)], LodGroup::ID.0, "levels[0].max_distance")
        .unwrap();
    assert_eq!(review.sources[0].field.source, "levels[1].max_distance");
    assert_eq!(review.sources[1].field.local, "levels[1].max_distance");
    state.apply_edit_plan(&review.plan).unwrap();
    let w = state.world();
    for (n, rows) in [
        (23, [(CUBE, 8.), (BALL, 24.)]),
        (24, [(BALL, 24.), (CUBE, 6.)]),
    ] {
        assert_eq!(
            w.get::<LodGroup>(w.key(id(n)).unwrap()).unwrap(),
            &levels(&rows)
        );
    }
    assert!(state.undo().unwrap() && state.world().world_data() == before);
}
#[test]
fn prefab_lod_rejects_ambiguous_missing_and_near_distance_without_writes() {
    for (local, source, field) in [
        (
            [(CUBE, 3.25), (BALL, 24.)],
            [(CUBE, 8.), (CUBE, 24.)],
            "max_distance",
        ),
        ([(CUBE, 3.25), (CUBE, 24.)], SOURCE, "max_distance"),
        ([(PLANE, 3.25), (BALL, 24.)], SOURCE, "max_distance"),
        (
            [(PLANE, 8.), (BALL, 24.)],
            [(CUBE, 8.), (BALL, 8.)],
            "model",
        ),
        (
            [(PLANE, 8.), (BALL, 24.)],
            [(CUBE, 8.000001), (BALL, 24.)],
            "model",
        ),
        ([(PLANE, 8.), (BALL, 8.)], SOURCE, "model"),
    ] {
        let (_tmp, mut ui) = fixture(
            [levels(&local), levels(&local)],
            [levels(&source), levels(&source)],
        );
        let state = &mut ui.app.state;
        let before = state.world().world_data();
        let path = format!("levels[0].{field}");
        assert!(
            state
                .revert_prefab_field(id(23), LodGroup::ID.0, &path)
                .is_err(),
            "{source:?} {path}"
        );
        assert!(state.world().world_data() == before && !state.can_undo());
    }
}

#[test]
#[ignore = "独立柱体副本，需 GPU 和 XGC_WINDOWS_OUTPUT"]
fn prefab_lod_at_three_widths() {
    use super::super::{
        gpu::{frames_at, press},
        text, visible_text,
    };
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let local = levels(&[(CUBE, 3.25), (BALL, 24.)]);
        let source = levels(&SOURCE);
        let second = levels(&[(PLANE, 8.), (BALL, 24.)]);
        let (tmp, mut ui) = fixture([local, second], [source.clone(), source.clone()]);
        super::slots::copy_sample(&tmp.0, "Resources/Box.glb");
        let app = &mut ui.app;
        app.state = super::EditorState::open(&tmp.0).unwrap();
        app.state.select(Some(id(23)));
        app.content_open = Some(false);
        let before = app.state.world().world_data();
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |tag: &str| out.join(format!("lod-{tag}-{w}.png"));
        app.field_query = "lod".into();
        press(w, &mut frame, app, "max_distance (m)", Some(&shot("list")));
        frame(app, vec![], None);
        let screen = frame(app, vec![], Some(&shot("review"))).0;
        text(&screen, "Source field    levels[1].max_distance");
        text(&screen, "Source LOD    builtin://cube    8 m");
        assert!(text(&screen, "Revert Field").y < h as f32 - 30.);
        let duplicate = levels(&[(CUBE, 6.), (CUBE, 8.)]);
        super::slots::components(&tmp.0, [duplicate, source.clone()]);
        press(w, &mut frame, app, "Revert Field", None);
        assert!(app.state.world().world_data() == before && !app.state.can_undo());
        press(w, &mut frame, app, "max_distance (m)", None);
        let blocked = frame(app, vec![], Some(&shot("blocked"))).0;
        assert!(visible_text(&blocked, "Revert Field").is_none());
        super::slots::components(&tmp.0, [source.clone(), source]);
        for label in ["max_distance (m)", "max_distance (m)", "Revert Field"] {
            press(w, &mut frame, app, label, None);
        }
        frame(app, vec![], None);
        frame(app, vec![], Some(&shot("restored")));
        let world = app.state.world();
        assert_eq!(
            world
                .get::<LodGroup>(world.key(id(23)).unwrap())
                .unwrap()
                .levels,
            levels(&[(CUBE, 8.), (BALL, 24.)]).levels
        );
        press(w, &mut frame, app, "Undo", None);
        assert!(app.state.world().world_data() == before);
        app.state.select(Some(id(24)));
        app.field_query = "lod".into();
        frame(app, vec![], None);
        let missing = levels(&[(BALL, 24.), ("builtin://missing", 8.)]);
        super::slots::components(&tmp.0, [levels(&SOURCE), missing]);
        press(w, &mut frame, app, "model", None);
        frame(app, vec![], None);
        let fault = frame(app, vec![], Some(&shot("unavailable"))).0;
        text(&fault, "#24  Model source unavailable. Unknown built-in model  builtin://missing. Fix the source prefab and reopen the field.");
        assert!(visible_text(&fault, "Revert Field").is_none());
        assert_eq!(app.state.world().world_data(), before);
        super::slots::components(&tmp.0, [levels(&SOURCE), levels(&SOURCE)]);
        press(w, &mut frame, app, "model", None);
        press(w, &mut frame, app, "model", None);
        frame(app, vec![], None);
        let screen = frame(app, vec![], Some(&shot("model"))).0;
        text(&screen, "Source field    levels[1].model");
        text(&screen, "Source LOD    builtin://cube    8 m");
        assert!(text(&screen, "Revert Field").y < h as f32 - 30.);
        press(w, &mut frame, app, "Revert Field", None);
        frame(app, vec![], None);
        frame(app, vec![], Some(&shot("model-restored")));
        let world = app.state.world();
        assert_eq!(
            world
                .get::<LodGroup>(world.key(id(24)).unwrap())
                .unwrap()
                .levels,
            levels(&[(CUBE, 8.), (BALL, 24.)]).levels
        );
        press(w, &mut frame, app, "Undo", None);
        assert_eq!(app.state.world().world_data(), before);
    }
}

#[test]
fn prefab_lod_stale_model_key_never_writes_the_old_distance() {
    let left = levels(&[(CUBE, 3.25), (BALL, 24.)]);
    let right = levels(&SOURCE);
    let (tmp, mut ui) = fixture([left.clone(), left], [right.clone(), right.clone()]);
    ui.app.state.select(Some(id(23)));
    ui.app.field_query = "lod".into();
    let before = ui.app.state.world().world_data();
    super::click(&mut ui, "max_distance (m)");
    super::slots::components(&tmp.0, [levels(&[(BALL, 24.), (PLANE, 8.)]), right]);
    super::click(&mut ui, "Revert Field");
    assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
}

#[test]
fn prefab_lod_group_fails_atomically_on_later_ambiguity() {
    let local = levels(&[(CUBE, 3.25), (BALL, 24.)]);
    let (tmp, mut ui) = fixture(
        [local.clone(), local],
        [levels(&SOURCE), levels(&[(CUBE, 8.), (CUBE, 6.)])],
    );
    let state = &mut ui.app.state;
    let before = state.world().world_data();
    let inspect =
        || state.prefab_field_plan(&[id(23), id(24)], LodGroup::ID.0, "levels[0].max_distance");
    assert!(inspect().is_err());
    assert!(state.world().world_data() == before && !state.can_undo());
    super::slots::components(&tmp.0, [levels(&SOURCE), levels(&SOURCE)]);
    let plan = inspect().unwrap().plan;
    state.apply_edit_plan(&plan).unwrap();
    assert!(state.undo().unwrap() && state.world().world_data() == before);
}

#[test]
fn prefab_lod_unavailable_model_must_not_overwrite_draft() {
    let local = levels(&[(CUBE, 8.), (BALL, 24.)]);
    let source = levels(&[("builtin://missing-lod", 8.), (BALL, 24.)]);
    let (_tmp, mut ui) = fixture([local.clone(), local], [source.clone(), source]);
    let state = &mut ui.app.state;
    let before = state.world().world_data();
    assert!(state
        .revert_prefab_field(id(23), LodGroup::ID.0, "levels[0].model")
        .is_err());
    assert!(state.world().world_data() == before && !state.can_undo());
}
#[test]
fn prefab_lod_distance_matches_original_signed_unlimited_value() {
    let local = levels(&[(PLANE, -1.), (BALL, 0.)]);
    let source = levels(&[(BALL, 0.), (CUBE, -1.)]);
    let (_tmp, mut ui) = fixture([local.clone(), local], [source.clone(), source]);
    let state = &mut ui.app.state;
    state
        .revert_prefab_field(id(23), LodGroup::ID.0, "levels[0].model")
        .unwrap();
    let w = state.world();
    assert_eq!(
        w.get::<LodGroup>(w.key(id(23)).unwrap()).unwrap(),
        &levels(&[(CUBE, -1.), (BALL, 0.)])
    );
}
