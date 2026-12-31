//! 核对 LOD 绑定、整列表范围和重名恢复，重开后沿实际取景路径检查可见模型。
use super::*;
use xgc_world::{ComponentData, LodGroup, LodLevel};

const VARIANT: &str = "Prefabs/Detail.prefab.json";
const WARNING: &str = "Variant blocked";
const CUBE: &str = "builtin://cube";
const SPHERE: &str = "builtin://sphere";
const PLANE: &str = "builtin://plane";
const ADDRESS: &str = "Model  builtin://cube";
const ISSUE: &str =
    "Multiple LOD levels match. Check duplicate models or distances and preview again.";

fn sample() -> (Scratch, HierarchyUi<'static>) {
    let (project, mut ui) = pillar();
    populate(&project.0, &mut ui.app.state);
    (project, ui)
}

fn populate(project: &Path, state: &mut EditorState) {
    let levels = [(CUBE, 8.), (SPHERE, 24.)]
        .map(|(name, max_distance)| LodLevel {
            model: name.into(),
            max_distance,
        })
        .to_vec();
    let id = add_variant(
        project,
        state,
        VARIANT,
        ComponentData::from_component(&LodGroup { levels }),
    );
    state
        .edit_field(
            id,
            LodGroup::ID.0,
            "levels[0].max_distance",
            Value::F64(3.25),
        )
        .unwrap();
}

fn conflict(state: &mut EditorState) {
    let id = EntityId::from_raw(22);
    state.select(Some(id));
    state
        .edit_field(
            id,
            LodGroup::ID.0,
            "levels[1].model",
            Value::String(CUBE.into()),
        )
        .unwrap();
}

#[test]
fn variant_lod_preview_shows_binding_before_commit() {
    let (tmp, mut ui) = sample();
    let path = tmp.0.join(VARIANT);
    let before = fs::read(&path).unwrap();
    click(&mut ui, "Apply");
    let screen = ui.frame(vec![]);
    text(&screen, "LOD bindings");
    text(&screen, ADDRESS);
    click(&mut ui, "Cancel");
    let id = ui.app.state.selected().unwrap();
    ui.app
        .state
        .edit_field(
            id,
            LodGroup::ID.0,
            "levels[1].model",
            Value::String(PLANE.into()),
        )
        .unwrap();
    click(&mut ui, "Apply");
    let screen = ui.frame(vec![]);
    text(&screen, ADDRESS);
    text(&screen, "Distance  24 m");
    click(&mut ui, "Cancel");
    assert_eq!(fs::read(path).unwrap(), before);
}

#[test]
fn variant_lod_preview_stops_conflict_before_confirm() {
    let (tmp, mut ui) = sample();
    ui.app.state.apply_selected_prefab().unwrap();
    conflict(&mut ui.app.state);
    let draft = ui.app.state.world().world_data();
    let files = || [VARIANT, ASSET, SCENE, MANIFEST].map(|p| fs::read(tmp.0.join(p)).unwrap());
    let before = files();
    click(&mut ui, "Apply");
    let screen = ui.frame(vec![]);
    text(&screen, WARNING);
    text(&screen, VARIANT);
    text(&screen, ISSUE);
    click(&mut ui, "Apply Changes");
    text(&ui.frame(vec![]), WARNING);
    assert!(files() == before && ui.app.state.world().world_data() == draft);
    click(&mut ui, "Undo");
    text(
        &ui.frame(vec![]),
        "Scene, selection or draft changed. Preview again.",
    );
    // 撤销后在原对象上另起一条分支，修订号相同也不能沿用旧诊断。
    ui.app
        .state
        .edit_field(
            EntityId::from_raw(22),
            LodGroup::ID.0,
            "levels[1].model",
            Value::String(PLANE.into()),
        )
        .unwrap();
    assert_eq!(ui.app.state.world().revision(), draft.revision);
    let screen = ui.frame(vec![]);
    text(&screen, "Scene, selection or draft changed. Preview again.");
    assert!(visible_text(&screen, WARNING).is_none());
    click(&mut ui, "Preview Selection");
    assert!(visible_text(&ui.frame(vec![]), WARNING).is_none());
    assert!(files() == before);
}

#[test]
#[ignore = "需 XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT 及 GPU，使用独立工程副本"]
fn variant_lod_at_three_widths() {
    use super::super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let tmp = Scratch::new();
        let target = tmp.0.join("LOD Review");
        let mut state = EditorState::load(&root, false).unwrap();
        state.save_project_as(&target).unwrap();
        state.select(Some(EntityId::from_raw(22)));
        populate(&target, &mut state);
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |tag: &str| out.join(format!("lod-{tag}-{w}.png"));
        let read = || {
            [ASSET, VARIANT, MANIFEST, "scenes/showcase.json"]
                .map(|p| fs::read(target.join(p)).unwrap())
        };
        let original = read();
        frame(&mut app, vec![], None);
        app.request_apply();
        frame(&mut app, vec![], None);
        let screen = frame(&mut app, vec![], None).0;
        text(&screen, ADDRESS);
        assert!(read() == original);
        press(
            w,
            &mut frame,
            &mut app,
            "Apply Changes",
            Some(&shot("binding")),
        );
        let saved = read();
        assert!(saved[1] != original[1] && saved[0] == original[0] && saved[2..] == original[2..]);
        let id = app.state.selected().unwrap();
        app.state
            .edit_field(
                id,
                LodGroup::ID.0,
                "levels[1].model",
                Value::String(PLANE.into()),
            )
            .unwrap();
        app.request_apply();
        frame(&mut app, vec![], None);
        let screen = frame(&mut app, vec![], Some(&shot("model"))).0;
        text(&screen, "Distance  24 m");
        text(&screen, ADDRESS);
        press(w, &mut frame, &mut app, "Cancel", None);
        assert!(app.state.undo().unwrap() && read() == saved);
        reorder(&mut app.state, id);
        app.request_apply();
        frame(&mut app, vec![], None);
        text(
            &frame(&mut app, vec![], Some(&shot("order"))).0,
            "Replace entire LOD list",
        );
        press(w, &mut frame, &mut app, "Cancel", None);
        assert!(app.state.undo().unwrap() && read() == saved);
        conflict(&mut app.state);
        app.request_apply();
        frame(&mut app, vec![], None);
        let screen = frame(&mut app, vec![], None).0;
        text(&screen, WARNING);
        text(&screen, ISSUE);
        assert!(app.status.is_none());
        text(&screen, VARIANT);
        press(
            w,
            &mut frame,
            &mut app,
            "Apply Changes",
            Some(&shot("blocked")),
        );
        assert!(read() == saved);
        press(w, &mut frame, &mut app, "Undo", None);
        reorder(&mut app.state, EntityId::from_raw(22));
        text(
            &frame(&mut app, vec![], None).0,
            "Scene, selection or draft changed. Preview again.",
        );
        press(
            w,
            &mut frame,
            &mut app,
            "Preview Selection",
            Some(&shot("stale")),
        );
        let screen = frame(&mut app, vec![], None).0;
        assert!(visible_text(&screen, WARNING).is_none());
        text(&screen, SPHERE);
        press(
            w,
            &mut frame,
            &mut app,
            "Apply Changes",
            Some(&shot("retry")),
        );
        let written = read();
        assert!(written[0] != saved[0] && written[1..] == saved[1..]);
        let mut fresh = EditorState::open(&target).unwrap();
        let id = fresh
            .instantiate_prefab_file(Path::new(VARIANT), None)
            .unwrap();
        let world = fresh.world();
        let key = world.key(id).unwrap();
        let rows = &world.get::<LodGroup>(key).unwrap().levels;
        assert_eq!(rows[0].model, SPHERE);
        assert_eq!(rows[1].max_distance, 3.25);
        assert_eq!(world.model_at_distance(key, || 2., 1.), Some(CUBE));
        assert_eq!(world.model_at_distance(key, || 5., 1.), Some(SPHERE));
    }
}
fn reorder(state: &mut EditorState, id: EntityId) {
    let mut group = state
        .world()
        .get::<LodGroup>(state.world().key(id).unwrap())
        .unwrap()
        .clone();
    group.levels.reverse();
    state
        .edit_field(
            id,
            LodGroup::ID.0,
            "levels",
            group.get_field("levels").unwrap(),
        )
        .unwrap();
}
