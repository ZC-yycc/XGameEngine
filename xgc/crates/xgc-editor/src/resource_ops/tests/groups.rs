//! 只从原生工程文件和当前草稿构造引用。相同资源值不能代替预制体来源和成员标识。
use super::super::selection::{Group, Visit};
use super::*;
use crate::scene_ops::draft::{Choice, Outcome};
use xgc_store::{NestedPrefab, PrefabDefinition, PrefabOp};
use xgc_world::{PrefabFieldOverride, PrefabInstance};

const BOX: &str = "Resources/Box.glb";
const FOX: &str = "Resources/Fox.gltf";
const BASE: &str = "Resources/base.prefab.json";
const LAYER: &str = "Resources/layer.prefab.json";
const MOUNT: EntityId = EntityId::from_raw(55);

fn save(tmp: &Scratch, path: &str, definition: PrefabDefinition, digit: char) -> String {
    let guid = digit.to_string().repeat(32);
    xgc_store::save_prefab(&tmp.0.join(path), &definition).unwrap();
    fs::write(
        tmp.0.join(format!("{path}.meta")),
        format!(r#"(guid: "{guid}", kind: Prefab)"#),
    )
    .unwrap();
    format!("guid://{guid}")
}

fn base_project() -> (Scratch, String, String, String) {
    let tmp = model_project();
    let (library, _) = index(&open(&tmp, SPINNER));
    let cube = library.reference(BOX).unwrap().to_owned();
    let fox = library.reference(FOX).unwrap().to_owned();
    let mut world = xgc_store::load_world(&tmp.0.join("showcase.json")).unwrap();
    let mesh = world.entities[0]
        .components
        .iter_mut()
        .find(|c| c.component == MeshRenderer::ID)
        .unwrap();
    mesh.fields
        .iter_mut()
        .find(|(name, _)| name == "model")
        .unwrap()
        .1 = Value::String(cube.clone());
    let base = save(&tmp, BASE, PrefabDefinition::Flat { world }, 'a');
    (tmp, base, cube, fox)
}

fn variant(tmp: &Scratch, base: String, model: &str) {
    save(
        tmp,
        LAYER,
        PrefabDefinition::Variant {
            base: base.clone(),
            structure: vec![PrefabOp::Mount {
                nested: NestedPrefab {
                    guid: base,
                    parent: SPINNER,
                    members: vec![(SPINNER, MOUNT)],
                },
            }],
            overrides: vec![PrefabFieldOverride {
                component: MeshRenderer::ID,
                source_id: SPINNER,
                field_path: "model".into(),
                value: Value::String(model.into()),
            }],
        },
        'b',
    );
}

fn references(state: &mut EditorState, slot: Binding, path: &str) -> Picker {
    let (library, files) = index(state);
    Picker::open(
        state,
        &library,
        &files,
        Target::References(slot),
        Some(path),
    )
    .unwrap()
}

#[test]
fn reference_group_different_instance_source_cannot_authorize_saving_or_discarding() {
    for choice in [Choice::Save, Choice::Discard] {
        let (tmp, _, _, _) = base_project();
        let other = xgc_store::decode_prefab(&fs::read(tmp.0.join(BASE)).unwrap()).unwrap();
        let alternate = save(&tmp, LAYER, other, 'b');
        let mut state = open(&tmp, SPINNER);
        state.open_scene("empty.json").unwrap();
        let id = state
            .instantiate_prefab_file(Path::new(BASE), None)
            .unwrap();
        state.save().unwrap();
        state.open_scene("showcase.json").unwrap();
        state.set_entity_position(SPINNER, [7., 8., 9.]).unwrap();
        let before = state.world().world_data();
        let pick = references(&mut state, Binding::Model, BOX);
        pick.filter(&mut state, Group::Scenes).unwrap();
        let row = pick
            .selection(&state)
            .unwrap()
            .usages()
            .iter()
            .find(|r| r.source == "empty.json" && r.entity == id)
            .unwrap()
            .clone();
        let Visit::Confirm(mut request) = state.locate_resource(&row).unwrap() else {
            panic!("必须确认草稿")
        };
        // 在确认期间只换来源，目标关卡、实体、字段、成员编号和模型 GUID 都保持不变。
        let path = tmp.0.join("empty.json");
        let mut scene = xgc_store::load_world(&path).unwrap();
        let member = scene.entities.iter_mut().find(|e| e.id == id).unwrap();
        let link = member
            .components
            .iter_mut()
            .find(|c| c.component == PrefabInstance::ID)
            .unwrap();
        link.fields
            .iter_mut()
            .find(|(name, _)| name == "source")
            .unwrap()
            .1 = Value::String(alternate);
        xgc_store::save_world(&path, &scene).unwrap();
        let disk = snapshot(&tmp.0);
        assert!(
            matches!(request.decide(&mut state, choice),Err(e) if e.contains("Reference changed")),
            "Changed prefab source accepted"
        );
        assert!(state.is_dirty() && state.can_undo());
        assert_eq!(state.current_scene(), Some("showcase.json"));
        assert_eq!(before, state.world().world_data());
        assert!(snapshot(&tmp.0) == disk);
        assert!(matches!(
            request.decide(&mut state, Choice::Cancel),
            Ok(Outcome::Cancel)
        ));
        let back = state.back_to_references().unwrap();
        let view = back.selection(&state).unwrap();
        assert_eq!(view.group(), Group::Scenes);
        let target = view
            .usages()
            .iter()
            .find(|r| r.entity == id && r.source == "empty.json")
            .unwrap();
        assert_eq!(
            view.report().chain(target)[0].0,
            format!("Instance    {LAYER}    #16")
        );
        let Visit::Confirm(mut retry) = state.locate_resource(&target.clone()).unwrap() else {
            panic!("重试仍需确认")
        };
        assert!(matches!(
            retry.decide(&mut state, choice),
            Ok(Outcome::Done)
        ));
        assert_eq!(state.focused_resource(), Some((id, Binding::Model)));
    }
}

#[test]
fn reference_group_variant_base_mount_and_override_are_distinct() {
    let (tmp, base, cube, fox) = base_project();
    variant(&tmp, base, &fox);
    let mut state = open(&tmp, SPINNER);
    let root = state
        .instantiate_prefab_file(Path::new(LAYER), None)
        .unwrap();
    let before = state.world().world_data();
    let disk = snapshot(&tmp.0);
    let picker = references(&mut state, Binding::Model, BOX);
    let view = picker.selection(&state).unwrap();
    assert!(
        view.report().errors.is_empty(),
        "{:?}",
        view.report().errors
    );
    let rows = view.usages();
    assert_eq!(rows.len(), 3);
    assert!(!rows[0].prefab);
    assert_eq!(view.report().relation(&rows[0]), "Inherited");
    assert_eq!(
        view.report().chain(&rows[0]),
        [
            (format!("Instance    {LAYER}    #55"), cube.as_str()),
            (format!("Mount    {BASE}    #16"), cube.as_str()),
        ]
    );
    picker.filter(&mut state, Group::Prefabs).unwrap();
    let view = picker.selection(&state).unwrap();
    assert_eq!(view.usages().len(), 2);
    let direct = view.usages().iter().find(|r| r.source == BASE).unwrap();
    assert_eq!(view.report().relation(direct), "Direct");
    assert!(view.report().chain(direct).is_empty());
    let mount = view.usages().iter().find(|r| r.source == LAYER).unwrap();
    assert_eq!(mount.entity, MOUNT);
    assert_eq!(view.report().relation(mount), "Inherited");
    let (library, _) = index(&state);
    picker.choose(&mut state, &library, FOX).unwrap();
    let view = picker.selection(&state).unwrap();
    assert_eq!(view.usages().len(), 1);
    let row = &view.usages()[0];
    assert_eq!(row.reference, fox);
    assert_eq!(view.report().relation(row), "Override");
    assert_eq!(
        view.report().chain(row),
        [(format!("Base    {BASE}    #16"), cube.as_str())]
    );
    assert!(snapshot(&tmp.0) == disk);
    fs::remove_file(tmp.0.join(BASE)).unwrap();
    let (library, files) = index(&state);
    picker.refresh(&mut state, &library, &files).unwrap();
    picker.filter(&mut state, Group::Scenes).unwrap();
    let view = picker.selection(&state).unwrap();
    assert!(!view.report().errors.is_empty());
    assert_eq!(view.usages().len(), 1);
    assert_eq!(view.report().relation(&view.usages()[0]), "Unknown");
    assert_eq!(
        view.report().chain(&view.usages()[0])[0].1,
        "Source not available"
    );
    assert_eq!(state.selected(), Some(root));
    assert_eq!(before, state.world().world_data());
}

#[test]
fn reference_group_explicit_same_value_and_scene_override_have_different_sources() {
    let (tmp, base, cube, fox) = base_project();
    // 变体显式设为和基底一样的值，不能把它归成继承。嵌套项的来源是同一个基底。
    variant(&tmp, base, &cube);
    let mut state = open(&tmp, SPINNER);
    let root = state
        .instantiate_prefab_file(Path::new(LAYER), None)
        .unwrap();
    let picker = references(&mut state, Binding::Model, BOX);
    picker.filter(&mut state, Group::Prefabs).unwrap();
    let view = picker.selection(&state).unwrap();
    let doc = view.report();
    let origin = |id| {
        view.usages()
            .iter()
            .find(|r| r.source == LAYER && r.entity == id)
            .unwrap()
    };
    assert_eq!(doc.relation(origin(SPINNER)), "Override");
    assert_eq!(doc.relation(origin(MOUNT)), "Inherited");
    let mount = origin(MOUNT).clone();
    picker.inspect_source(&mut state, &mount).unwrap();
    let view = picker.selection(&state).unwrap();
    assert_eq!(view.source_detail().unwrap().entity, MOUNT);
    assert_eq!(
        view.report().chain(view.source_detail().unwrap())[0].0,
        format!("Mount    {BASE}    #16")
    );
    picker.filter(&mut state, Group::Scenes).unwrap();
    let view = picker.selection(&state).unwrap();
    assert!(view.source_detail().is_none());
    assert_eq!(view.group_count(Group::Scenes), 2);
    assert!(view
        .usages()
        .iter()
        .all(|r| view.report().relation(r) == "Inherited"));
    let nested = view
        .usages()
        .iter()
        .find(|r| r.entity != root)
        .unwrap()
        .clone();
    state
        .edit_field(
            nested.entity,
            MeshRenderer::ID.0,
            "model",
            Value::String(fox.clone()),
        )
        .unwrap();
    assert!(picker.inspect_source(&mut state, &nested).is_err());
    let (library, files) = index(&state);
    picker.refresh(&mut state, &library, &files).unwrap();
    picker.choose(&mut state, &library, FOX).unwrap();
    let view = picker.selection(&state).unwrap();
    assert_eq!(view.usages().len(), 1);
    let row = &view.usages()[0];
    assert_eq!((row.entity, &row.reference), (nested.entity, &fox));
    assert_eq!(view.report().relation(row), "Override");
    assert_eq!(
        view.report().chain(row),
        [
            (format!("Instance    {LAYER}    #55"), cube.as_str()),
            (format!("Mount    {BASE}    #16"), cube.as_str())
        ]
    );
    assert!(state.undo().unwrap());
    assert_eq!(
        Binding::Model.current(&state, nested.entity),
        Some(cube.as_str())
    );
    assert!(state.redo().unwrap());
    assert_eq!(
        Binding::Model.current(&state, nested.entity),
        Some(fox.as_str())
    );
}

#[test]
fn reference_group_stale_details_cannot_redirect_or_dismiss_the_visible_row() {
    let (tmp, base, _, fox) = base_project();
    variant(&tmp, base, &fox);
    let mut state = open(&tmp, SPINNER);
    state
        .instantiate_prefab_file(Path::new(LAYER), None)
        .unwrap();
    let picker = references(&mut state, Binding::Model, BOX);
    let view = picker.selection(&state).unwrap();
    let scene = view.usages()[0].clone();
    let prefab = view.usages()[1].clone();
    let (library, files) = index(&state);
    picker.filter(&mut state, Group::Prefabs).unwrap();
    assert!(picker.inspect_source(&mut state, &scene).is_err());
    picker.inspect_source(&mut state, &prefab).unwrap();
    picker.choose(&mut state, &library, FOX).unwrap();
    assert!(picker.selection(&state).unwrap().source_detail().is_none());
    assert!(picker.inspect_source(&mut state, &prefab).is_err());
    picker.choose(&mut state, &library, BOX).unwrap();
    picker.inspect_source(&mut state, &prefab).unwrap();
    picker.refresh(&mut state, &library, &files).unwrap();
    assert!(picker.selection(&state).unwrap().source_detail().is_none());
    assert!(picker.inspect_source(&mut state, &prefab).is_err());
    picker.filter(&mut state, Group::All).unwrap();
    let current = picker.selection(&state).unwrap().usages()[0].clone();
    picker.inspect_source(&mut state, &current).unwrap();
    assert!(picker.back_to_list(&mut state, &scene).is_err());
    assert!(state.locate_resource(&current).is_err());
    picker.hide(&mut state).unwrap();
    assert!(picker.back_to_list(&mut state, &current).is_err());
    let restored = state.resource_selection().unwrap();
    let picker = restored.picker();
    let detail = restored.source_detail().unwrap().clone();
    assert_eq!(detail.entity, scene.entity);
    assert!(picker.back_to_list(&mut state, &current).is_err());
    picker.back_to_list(&mut state, &detail).unwrap();
    picker.inspect_source(&mut state, &detail).unwrap();
    picker.find_broken(&mut state).unwrap();
    assert!(picker.selection(&state).unwrap().source_detail().is_none());
    assert!(picker.inspect_source(&mut state, &detail).is_err());
}

#[test]
fn reference_group_rechecks_member_when_guid_is_unchanged() {
    let (tmp, base, cube, _) = base_project();
    variant(&tmp, base, &cube);
    let mut state = open(&tmp, SPINNER);
    let root = state
        .instantiate_prefab_file(Path::new(LAYER), None)
        .unwrap();
    let picker = references(&mut state, Binding::Model, BOX);
    let view = picker.selection(&state).unwrap();
    let row = view
        .usages()
        .iter()
        .find(|r| r.entity == root && !r.prefab)
        .unwrap();
    assert!(row.validate(state.world()).is_ok());
    // 同一资产内互换两条来源标记。两个成员都引用同一模型。
    let mut data = state.world().world_data();
    for e in &mut data.entities {
        let Some(marker) = e
            .components
            .iter_mut()
            .find(|c| c.component == PrefabInstance::ID)
        else {
            continue;
        };
        let new = if e.id == root { MOUNT } else { SPINNER };
        marker
            .fields
            .iter_mut()
            .find(|(name, _)| name == "source_id")
            .unwrap()
            .1 = Value::Entity(new.raw());
    }
    let mut replacement = xgc_world::World::new();
    replacement.restore_world_data(&data).unwrap();
    assert_eq!(
        Binding::Model.in_world(&replacement, root),
        Some(cube.as_str())
    );
    assert!(row.validate(&replacement).is_err());
}

#[test]
fn viewport_resolves_guid_models_from_the_open_project() {
    let (a, _, cube, _) = base_project();
    let (b, _, _, _) = base_project();
    // 两份工程故意用同一 GUID 指向不同网格。对照反查、选择器预览和视口实际读入的顶点。
    let left = b.0.join(format!("{BOX}.meta"));
    let right = b.0.join(format!("{FOX}.meta"));
    let metadata = fs::read(&left).unwrap();
    fs::copy(&right, &left).unwrap();
    fs::write(&right, metadata).unwrap();
    // 作者操作需要向工程预留实体编号。先保存两份工程，再逐份只读打开。
    let prepare = |tmp: &Scratch| {
        let mut state = open(tmp, SPINNER);
        let id = state
            .instantiate_prefab_file(Path::new(BASE), None)
            .unwrap();
        state.save().unwrap();
        id
    };
    let first = prepare(&a);
    let second = prepare(&b);
    let mut counts = Vec::new();
    for (dir, id, path) in [(&a, first, BOX), (&b, second, FOX), (&a, first, BOX)] {
        let disk = snapshot(&dir.0);
        let mut state = EditorState::load(&dir.0, false).unwrap();
        let guid = Binding::Model.current(&state, id).unwrap().to_owned();
        assert_eq!(guid, cube);
        let picker = references(&mut state, Binding::Model, &guid);
        let view = picker.selection(&state).unwrap();
        assert_eq!(view.path(), Some(path));
        assert_eq!(view.group_count(Group::Scenes), 1);
        assert_eq!(view.group_count(Group::Prefabs), 1);
        let Some(Ok(Preview::Model(preview))) = view.preview() else {
            panic!("缺少模型预览")
        };
        let mut cache = xgc_render::MeshCache::with_assets(state.asset_paths());
        assert_eq!(cache.root(), state.project_root().unwrap());
        let mesh = cache.get(&guid).unwrap().unwrap();
        assert_eq!(mesh.positions, preview.positions);
        assert_eq!(mesh.indices, preview.indices);
        counts.push(mesh.positions.len());
        assert!(!state.is_dirty() && !state.can_undo());
        assert!(snapshot(&dir.0) == disk);
    }
    assert_ne!(counts[0], counts[1]);
    assert_eq!(counts[0], counts[2]);
}

#[test]
#[ignore = "需要 XGC_SAVE_PROJECT 指向准备完毕的原生 XGame"]
fn reference_group_xgame_middle_returns_to_the_filtered_read_only_list() {
    let project = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let disk = snapshot(&project);
    let mut state = EditorState::load(&project, false).unwrap();
    let before = state.world().world_data();
    let pick = references(&mut state, Binding::Model, BOX);
    pick.search(&mut state, "box").unwrap();
    let view = pick.selection(&state).unwrap();
    assert!(
        view.report().errors.is_empty(),
        "{:?}",
        view.report().errors
    );
    assert_eq!(view.group_count(Group::All), 6);
    assert_eq!(view.group_count(Group::Scenes), 3);
    assert_eq!(view.group_count(Group::Prefabs), 3);
    assert!(view
        .usages()
        .iter()
        .take(3)
        .all(|r| !r.prefab && view.report().relation(r) == "Inherited"));
    let first = view.usages()[0].clone();
    pick.inspect_source(&mut state, &first).unwrap();
    let view = pick.selection(&state).unwrap();
    let row = view.source_detail().unwrap();
    assert_eq!(row.entity, EntityId::from_raw(22));
    assert_eq!(
        view.report().chain(row),
        [(
            "Instance    Prefabs/Pillar.prefab.json    #36".to_owned(),
            row.reference.as_str()
        )]
    );
    pick.back_to_list(&mut state, &first).unwrap();
    pick.filter(&mut state, Group::Scenes).unwrap();
    let id = EntityId::from_raw(23);
    let view = pick.selection(&state).unwrap();
    let target = view
        .usages()
        .iter()
        .find(|r| r.entity == id)
        .unwrap()
        .clone();
    assert_eq!(target.name, "Middle");
    assert_eq!(target.source, "scenes/showcase.json");
    assert!(matches!(state.locate_resource(&target), Ok(Visit::Located)));
    assert_eq!(state.selected(), Some(id));
    assert_eq!(state.focused_resource(), Some((id, Binding::Model)));
    let back = state.back_to_references().unwrap();
    assert!(pick.selection(&state).is_err());
    let view = back.selection(&state).unwrap();
    assert_eq!(view.query(), "box");
    assert_eq!(view.path(), Some(BOX));
    assert_eq!(view.group(), Group::Scenes);
    assert!(view.source_detail().is_none());
    assert!(matches!(view.target(), Target::References(Binding::Model)));
    assert_eq!(view.usages().len(), 3);
    assert!(back.inspect_source(&mut state, &target).is_err());
    back.filter(&mut state, Group::Prefabs).unwrap();
    let view = back.selection(&state).unwrap();
    assert_eq!(view.usages().len(), 3);
    assert!(view
        .usages()
        .iter()
        .all(|r| r.prefab && view.report().relation(r) == "Direct"));
    assert!(back.clear(&mut state).is_err());
    for (slot, path) in [
        (Binding::Audio, "Resources/Audio/Beep.wav"),
        (Binding::Script(None), "Scripts/Jumper.lua"),
    ] {
        let pick = references(&mut state, slot, path);
        assert_eq!(pick.selection(&state).unwrap().path(), Some(path));
        pick.find_broken(&mut state).unwrap();
        let view = pick.selection(&state).unwrap();
        assert!(view.path().is_none());
        assert!(view.source_detail().is_none());
    }
    assert_eq!(before, state.world().world_data());
    assert!(!state.is_dirty() && !state.can_undo());
    assert!(snapshot(&project) == disk);
    eprintln!("Box.glb   3 scene fields + 3 prefab fields   Pillar #36   Middle #23   box");
}
