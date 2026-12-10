//! 从编辑器入口验证变体继承、来源身份和整树 Revert。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use xgc_base::EntityId;
use xgc_editor::EditorState;
use xgc_store::{
    load_project, save_prefab, save_project, save_world, PrefabDefinition, ProjectContent,
    ProjectManifest, PROJECT_FORMAT_VERSION,
};
use xgc_world::{
    AnimEvent, Animator, Component, ComponentData, EntityData, Parent, PrefabFieldOverride,
    PrefabInstance, Transform, Value, WorldData,
};

const MANIFEST: &str = "project.xgc";
const FIRST_SCENE: &str = "scenes/a.json";
const SECOND_SCENE: &str = "scenes/b.json";
const BASE: &str = "Prefabs/base.prefab.json";
const VARIANT: &str = "Prefabs/variant.prefab.json";
const BASE_META: &str = "Prefabs/base.prefab.json.meta";
const VARIANT_META: &str = "Prefabs/variant.prefab.json.meta";
const BASE_GUID: &str = "0123456789abcdef0123456789abcdef";
const VARIANT_GUID: &str = "fedcba9876543210fedcba9876543210";
const FIRST_ID: u64 = 10;
const SOURCE_ROOT: u64 = 3;
const SOURCE_CHILD: u64 = 4;
const VARIANT_SCALE: [f32; 3] = [2.0; 3];
const LEAF: &str = "Prefabs/leaf.prefab.json";
const LEAF_META: &str = "Prefabs/leaf.prefab.json.meta";
const LEAF_GUID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const GUARDED: [&str; 7] = [
    MANIFEST,
    FIRST_SCENE,
    SECOND_SCENE,
    BASE,
    VARIANT,
    BASE_META,
    VARIANT_META,
];

#[test]
fn variant_revert_inherits_base_changes_and_preserves_identity_and_placement() {
    let fixture = Fixture::new();
    let base_position = [1.0, 2.0, 3.0];
    write_flat(&fixture.0.join(BASE), base_asset(base_position, [1.0; 3]));
    write_meta(&fixture.0.join(BASE_META), BASE_GUID);
    write_variant(&fixture.0.join(VARIANT));
    write_meta(&fixture.0.join(VARIANT_META), VARIANT_GUID);
    let guarded_files = [
        FIRST_SCENE,
        SECOND_SCENE,
        BASE,
        VARIANT,
        BASE_META,
        VARIANT_META,
    ];
    let before_instantiation = guarded_files.map(|path| fs::read(fixture.0.join(path)).unwrap());

    let mut editor = EditorState::open(&fixture.0).unwrap();
    let root = editor
        .instantiate_prefab_file(Path::new(VARIANT), None)
        .unwrap_or_else(|err| panic!("应能按基资产实例化变体：{err}"));
    let scene_parent = EntityId::from_raw(1);
    let child = editor
        .entities()
        .into_iter()
        .find(|row| row.parent == Some(root))
        .expect("变体必须继承基资产的子节点")
        .id;
    assert_eq!(editor.entity_position(child), Some(base_position));
    assert_eq!(editor.entity_scale(child), Some(VARIANT_SCALE));
    assert_source(&editor, root, SOURCE_ROOT, true);
    assert_source(&editor, child, SOURCE_CHILD, false);
    let manifest = fixture.0.join(MANIFEST);
    assert_eq!(
        load_project(&manifest).unwrap().next_entity_id,
        FIRST_ID + 2
    );
    assert_eq!(
        guarded_files.map(|path| fs::read(fixture.0.join(path)).unwrap()),
        before_instantiation
    );

    let placed = Transform {
        position: [7.0, 8.0, 9.0],
        rotation: [0.0, 1.0, 0.0, 0.0],
        scale: [3.0; 3],
    };
    editor.set_entity_position(root, placed.position).unwrap();
    editor.set_entity_rotation(root, placed.rotation).unwrap();
    editor.set_entity_scale(root, placed.scale).unwrap();
    editor.add_component(root, Parent::NAME).unwrap();
    editor
        .edit_field(
            root,
            Parent::ID.0,
            "entity",
            Value::Entity(scene_parent.raw()),
        )
        .unwrap();
    editor.set_entity_scale(child, [9.0; 3]).unwrap();

    let new_base_position = [4.0, 5.0, 6.0];
    write_flat(
        &fixture.0.join(BASE),
        base_asset(new_base_position, [4.0; 3]),
    );
    let before_revert = guarded_files.map(|path| fs::read(fixture.0.join(path)).unwrap());
    let manifest_before = fs::read(&manifest).unwrap();
    editor.select(Some(child));
    assert_eq!(editor.revert_selected_prefab().unwrap(), 2);

    let world = editor.world();
    let root_key = world.key(root).expect("Revert 必须保留根的本地 ID");
    let child_key = world.key(child).expect("Revert 必须保留子节点的本地 ID");
    assert_eq!(world.get::<Transform>(root_key), Some(&placed));
    assert_eq!(world.get::<Parent>(root_key).unwrap().entity, scene_parent);
    assert_eq!(world.get::<Parent>(child_key).unwrap().entity, root);
    assert_eq!(editor.entity_position(child), Some(new_base_position));
    assert_eq!(editor.entity_scale(child), Some(VARIANT_SCALE));
    assert_source(&editor, root, SOURCE_ROOT, true);
    assert_source(&editor, child, SOURCE_CHILD, false);
    assert_eq!(fs::read(&manifest).unwrap(), manifest_before);
    assert_eq!(
        guarded_files.map(|path| fs::read(fixture.0.join(path)).unwrap()),
        before_revert
    );
}

#[test]
fn field_revert_reads_the_effective_variant_and_preserves_other_overrides() {
    let fixture = Fixture::new();
    write_flat(&fixture.0.join(BASE), base_asset([1.0; 3], [4.0; 3]));
    write_meta(&fixture.0.join(BASE_META), BASE_GUID);
    write_variant(&fixture.0.join(VARIANT));
    write_meta(&fixture.0.join(VARIANT_META), VARIANT_GUID);
    let mut editor = EditorState::open(&fixture.0).unwrap();
    let root = editor
        .instantiate_prefab_file(Path::new(VARIANT), None)
        .unwrap();
    let child = child_of(&editor, root);
    editor.select(Some(child));
    editor.save().unwrap();
    let guarded = fixture.bytes(GUARDED);
    let base = editor.world().world_data();
    assert!(!editor
        .revert_prefab_field(child, Transform::ID.0, "scale")
        .unwrap());
    assert!(!editor.is_dirty());
    assert_eq!(editor.world().world_data(), base);

    editor.set_entity_scale(child, [9.0; 3]).unwrap();
    editor.set_entity_position(child, [7.0; 3]).unwrap();
    let before = editor.world().world_data();
    editor.play(Default::default()).unwrap();
    assert!(editor
        .revert_prefab_field(child, Transform::ID.0, "scale")
        .unwrap_err()
        .contains("Play"));
    editor.stop();
    assert_eq!(editor.world().world_data(), before);

    let child_key = editor.world().key(child).unwrap();
    assert!(editor
        .revert_prefab_field(child, Transform::ID.0, "scale")
        .unwrap());
    assert_eq!(editor.world().key(child), Some(child_key));
    assert_eq!(editor.selected(), Some(child));
    assert_eq!(editor.entity_position(child), Some([7.0; 3]));
    assert_eq!(editor.entity_scale(child), Some(VARIANT_SCALE));
    assert_source(&editor, root, SOURCE_ROOT, true);
    assert_source(&editor, child, SOURCE_CHILD, false);
    assert!(editor.undo().unwrap());
    assert_eq!(editor.world().world_data(), before);
    assert!(editor.redo().unwrap());
    assert_eq!(editor.entity_scale(child), Some(VARIANT_SCALE));
    assert_eq!(fixture.bytes(GUARDED), guarded);
}

#[test]
fn invalid_variant_does_not_change_the_project_cursor_draft_or_history() {
    let fixture = Fixture::new();
    write_flat(&fixture.0.join(BASE), base_asset([1.0; 3], [1.0; 3]));
    write_meta(&fixture.0.join(BASE_META), BASE_GUID);
    write_variant(&fixture.0.join(VARIANT));
    let mut editor = EditorState::open(&fixture.0).unwrap();
    let initial = editor.world().world_data();
    let tracked = [
        MANIFEST,
        FIRST_SCENE,
        SECOND_SCENE,
        BASE,
        VARIANT,
        BASE_META,
    ];
    let before = fixture.bytes(tracked);
    let error = editor
        .instantiate_prefab_file(Path::new(VARIANT), None)
        .unwrap_err();
    assert!(error.contains("GUID"), "{error}");
    assert_eq!(fixture.bytes(tracked), before);
    assert_eq!(editor.world().world_data(), initial);
    assert_eq!(editor.selected(), None);
    assert!(!editor.is_dirty() && !editor.can_undo() && !editor.can_redo());

    write_meta(&fixture.0.join(VARIANT_META), VARIANT_GUID);
    let root = editor
        .instantiate_prefab_file(Path::new(VARIANT), None)
        .unwrap();
    let child = child_of(&editor, root);
    editor.select(Some(child));
    let draft = editor.world().world_data();
    let mut base = base_asset([1.0; 3], [1.0; 3]);
    base.entities.pop().unwrap();
    write_flat(&fixture.0.join(BASE), base);
    let before = fixture.bytes(GUARDED);

    let error = editor.revert_selected_prefab().unwrap_err();
    assert!(
        error.contains("variant.prefab.json") && error.contains("scale"),
        "{error}"
    );
    assert_eq!(fixture.bytes(GUARDED), before);
    assert_eq!(editor.world().world_data(), draft);
    assert_eq!(editor.selected(), Some(child));
    assert!(editor.is_dirty() && editor.can_undo() && !editor.can_redo());
    assert!(editor.undo().unwrap());
    assert_eq!(editor.world().world_data(), initial);
    assert!(!editor.can_undo());
    assert!(editor.redo().unwrap());
    assert_eq!(editor.world().world_data(), draft);
}

#[test]
fn apply_rejects_a_variant_source_without_changing_its_definition_or_base() {
    let fixture = Fixture::new();
    write_flat(&fixture.0.join(BASE), base_asset([1.0; 3], [1.0; 3]));
    write_meta(&fixture.0.join(BASE_META), BASE_GUID);
    write_variant(&fixture.0.join(VARIANT));
    write_meta(&fixture.0.join(VARIANT_META), VARIANT_GUID);
    let mut editor = EditorState::open(&fixture.0).unwrap();
    let root = editor
        .instantiate_prefab_file(Path::new(VARIANT), None)
        .unwrap();
    editor.save().unwrap();
    let child = child_of(&editor, root);
    let saved = editor.world().world_data();
    editor
        .edit_field(child, Transform::ID.0, "scale", Value::Vec3([9.0; 3]))
        .unwrap();
    editor.select(Some(child));
    let draft = editor.world().world_data();
    let files = fixture.bytes(GUARDED);
    let error = editor.apply_selected_prefab().unwrap_err();
    assert!(error.contains("预制体变体暂不支持 Apply"), "{error}");
    assert_eq!(fixture.bytes(GUARDED), files);
    assert_eq!(editor.world().world_data(), draft);
    assert_eq!(editor.selected(), Some(child));
    assert!(editor.is_dirty());
    assert!(editor.undo().unwrap());
    assert_eq!(editor.world().world_data(), saved);
    assert!(editor.redo().unwrap());
    assert_eq!(editor.world().world_data(), draft);
}

#[test]
fn value_apply_revalidates_transitive_variant_overrides_under_both_write_paths() {
    for registered in [true, false] {
        let fixture = Fixture::new();
        let mut base = base_asset([1.0; 3], [1.0; 3]);
        base.entities[0]
            .components
            .push(ComponentData::from_component(&Animator {
                events: vec![AnimEvent::new("step", 0.5)],
                ..Animator::default()
            }));
        write_flat(&fixture.0.join(BASE), base);
        write_meta(&fixture.0.join(BASE_META), BASE_GUID);
        write_variant(&fixture.0.join(VARIANT));
        write_meta(&fixture.0.join(VARIANT_META), VARIANT_GUID);
        write_variant_layer(
            &fixture.0.join(LEAF),
            VARIANT_GUID,
            vec![PrefabFieldOverride {
                source_id: EntityId::from_raw(SOURCE_ROOT),
                component: Animator::ID,
                field_path: "events[0].time".into(),
                value: Value::F64(1.25),
            }],
        );
        write_meta(&fixture.0.join(LEAF_META), LEAF_GUID);
        let standalone = fixture.0.join("standalone.json");
        let (mut editor, root) = if registered {
            let mut editor = EditorState::open(&fixture.0).unwrap();
            let root = editor
                .instantiate_prefab_file(Path::new(BASE), None)
                .unwrap();
            editor.save().unwrap();
            (editor, root)
        } else {
            let mut editor = EditorState::default();
            // 资产在项目内，场景不在清单中，应走独立值写的持锁回调。
            let root = editor
                .instantiate_prefab_file(&fixture.0.join(BASE), None)
                .unwrap();
            editor.save_as(&standalone).unwrap();
            assert!(editor.project_root().is_none());
            (editor, root)
        };
        editor
            .edit_field(root, Animator::ID.0, "events", Value::List(Vec::new()))
            .unwrap();
        let world = editor.world();
        let key = world.key(root).unwrap();
        assert!(world.get::<Animator>(key).unwrap().events.is_empty());
        let draft = world.world_data();
        let file = editor.path().unwrap().to_path_buf();
        let guarded = [GUARDED.as_slice(), &[LEAF, LEAF_META]].concat();
        let before = fixture.bytes(guarded.iter().copied());
        let scene = fs::read(&file).unwrap();

        let error = editor.apply_selected_prefab().unwrap_err();
        assert!(
            error.contains("leaf.prefab.json") && error.contains("events[0].time"),
            "{error}"
        );
        assert_eq!(fs::read(&file).unwrap(), scene);
        assert_eq!(fixture.bytes(guarded.iter().copied()), before);
        assert_eq!(editor.world().world_data(), draft);
        assert_eq!(editor.selected(), Some(root));
        assert!(editor.is_dirty());
        assert!(!fixture.0.join(".xgc-prefab-apply.pending").exists());

        assert!(editor.undo().unwrap());
        editor
            .edit_field(root, Animator::ID.0, "speed", Value::F64(2.0))
            .unwrap();
        assert_eq!(editor.apply_selected_prefab().unwrap(), 2);
        assert_eq!(fs::read(&file).unwrap(), scene);
        let mut probe = EditorState::open(fixture.0.join(SECOND_SCENE)).unwrap();
        let leaf = probe
            .instantiate_prefab_file(Path::new(LEAF), None)
            .unwrap();
        let world = probe.world();
        let animator = world.get::<Animator>(world.key(leaf).unwrap()).unwrap();
        assert_eq!(animator.speed, 2.0);
        assert_eq!(animator.events, vec![AnimEvent::new("step", 1.25)]);
    }
}

#[test]
fn structural_apply_cannot_strand_a_variant_member_in_another_saved_scene() {
    let fixture = Fixture::new();
    write_flat(&fixture.0.join(BASE), base_asset([1.0; 3], [1.0; 3]));
    write_meta(&fixture.0.join(BASE_META), BASE_GUID);
    write_variant_layer(&fixture.0.join(VARIANT), BASE_GUID, Vec::new());
    write_meta(&fixture.0.join(VARIANT_META), VARIANT_GUID);
    let mut other = EditorState::open(fixture.0.join(SECOND_SCENE)).unwrap();
    let instance = other
        .instantiate_prefab_file(Path::new(VARIANT), None)
        .unwrap();
    assert_source(&other, child_of(&other, instance), SOURCE_CHILD, false);
    other.save().unwrap();

    let mut editor = EditorState::open(&fixture.0).unwrap();
    let root = editor
        .instantiate_prefab_file(Path::new(BASE), None)
        .unwrap();
    let child = child_of(&editor, root);
    editor.save().unwrap();
    editor.select(Some(child));
    editor.delete_selected().unwrap();
    editor.select(Some(root));
    let draft = editor.world().world_data();
    let before = fixture.bytes(GUARDED);
    let error = editor.apply_selected_prefab().unwrap_err();
    assert!(
        error.contains(SECOND_SCENE) && error.contains("变体实例"),
        "{error}"
    );
    assert_eq!(fixture.bytes(GUARDED), before);
    assert_eq!(editor.world().world_data(), draft);
    assert_eq!(editor.selected(), Some(root));
    assert!(!fixture.0.join(".xgc-prefab-apply.pending").exists());
    assert!(editor.undo().unwrap());
    assert!(editor.world().key(child).is_some());
}

#[test]
fn structural_apply_cannot_strand_a_variant_member_in_the_draft_or_history() {
    let fixture = Fixture::new();
    write_flat(&fixture.0.join(BASE), base_asset([1.0; 3], [1.0; 3]));
    write_meta(&fixture.0.join(BASE_META), BASE_GUID);
    write_variant_layer(&fixture.0.join(VARIANT), BASE_GUID, Vec::new());
    write_meta(&fixture.0.join(VARIANT_META), VARIANT_GUID);
    let mut editor = EditorState::open(&fixture.0).unwrap();
    let root = editor
        .instantiate_prefab_file(Path::new(BASE), None)
        .unwrap();
    let child = child_of(&editor, root);
    editor.save().unwrap();
    editor.select(Some(child));
    editor.delete_selected().unwrap();
    let instance = editor
        .instantiate_prefab_file(Path::new(VARIANT), None)
        .unwrap();
    let variant_child = child_of(&editor, instance);
    assert_source(&editor, variant_child, SOURCE_CHILD, false);
    let before = fixture.bytes(GUARDED);
    let draft = editor.world().world_data();

    editor.select(Some(root));
    let error = editor.apply_selected_prefab().unwrap_err();
    assert!(
        error.contains("当前草稿") && error.contains("变体实例"),
        "{error}"
    );
    assert_eq!(fixture.bytes(GUARDED), before);
    assert_eq!(editor.world().world_data(), draft);

    editor.select(Some(variant_child));
    editor.delete_selected().unwrap();
    editor.select(Some(root));
    let error = editor.apply_selected_prefab().unwrap_err();
    assert!(
        error.contains("撤销/重做历史") && error.contains("变体实例"),
        "{error}"
    );
    assert_eq!(fixture.bytes(GUARDED), before);
    assert!(editor.undo().unwrap());
    assert_eq!(editor.world().world_data(), draft);
    assert_source(&editor, variant_child, SOURCE_CHILD, false);
}

fn child_of(editor: &EditorState, root: EntityId) -> EntityId {
    editor
        .entities()
        .into_iter()
        .find(|row| row.parent == Some(root))
        .unwrap()
        .id
}

fn assert_source(editor: &EditorState, id: EntityId, source_id: u64, root: bool) {
    let world = editor.world();
    let key = world.key(id).unwrap();
    assert_eq!(
        world.get::<PrefabInstance>(key),
        Some(&PrefabInstance {
            source: format!("guid://{VARIANT_GUID}"),
            source_id,
            root,
        })
    );
}

fn base_asset(position: [f32; 3], scale: [f32; 3]) -> WorldData {
    document(vec![
        entity(
            SOURCE_ROOT,
            vec![ComponentData::from_component(&Transform::default())],
        ),
        entity(
            SOURCE_CHILD,
            vec![
                ComponentData::from_component(&Transform {
                    position,
                    scale,
                    ..Transform::default()
                }),
                ComponentData::from_component(&Parent {
                    entity: EntityId::from_raw(SOURCE_ROOT),
                }),
            ],
        ),
    ])
}

fn entity(id: u64, components: Vec<ComponentData>) -> EntityData {
    EntityData {
        id: EntityId::from_raw(id),
        revision: 0,
        components,
    }
}

fn document(entities: Vec<EntityData>) -> WorldData {
    WorldData {
        next_id: FIRST_ID,
        entities,
        ..WorldData::default()
    }
}

fn write_meta(path: &Path, guid: &str) {
    fs::write(path, format!(r#"(guid: "{guid}")"#)).unwrap();
}

fn write_variant(path: &Path) {
    write_variant_layer(
        path,
        BASE_GUID,
        vec![PrefabFieldOverride {
            source_id: EntityId::from_raw(SOURCE_CHILD),
            component: Transform::ID,
            field_path: "scale".into(),
            value: Value::Vec3(VARIANT_SCALE.map(f64::from)),
        }],
    );
}

fn write_variant_layer(path: &Path, base: &str, overrides: Vec<PrefabFieldOverride>) {
    save_prefab(
        path,
        &PrefabDefinition::Variant {
            base: format!("guid://{base}"),
            overrides,
        },
    )
    .unwrap();
}

fn write_flat(path: &Path, world: WorldData) {
    save_prefab(path, &PrefabDefinition::Flat { world }).unwrap();
}

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "xgc-prefab-variant-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let fixture = Self(root);
        save_world(
            &fixture.0.join(FIRST_SCENE),
            &document(vec![entity(1, vec![])]),
        )
        .unwrap();
        save_world(
            &fixture.0.join(SECOND_SCENE),
            &document(vec![entity(2, vec![])]),
        )
        .unwrap();
        save_project(
            &fixture.0.join(MANIFEST),
            &ProjectManifest {
                format_version: PROJECT_FORMAT_VERSION,
                native_plugins: Vec::new(),
                next_entity_id: FIRST_ID,
                name: "预制体变体".into(),
                scene_catalog: xgc_store::SceneCatalog::from_world_paths(
                    FIRST_SCENE,
                    [FIRST_SCENE, SECOND_SCENE],
                ),
                content: ProjectContent {
                    models: "Resources".into(),
                    textures: "Resources".into(),
                    audio: "Resources".into(),
                    shaders: None,
                    prefabs: "Prefabs".into(),
                    scripts: "Scripts".into(),
                },
                search_paths: Vec::new(),
                input: None,
                render: Default::default(),
                quality: Default::default(),
                layers: Default::default(),
            },
        )
        .unwrap();
        fixture
    }

    fn bytes<'a>(&self, files: impl IntoIterator<Item = &'a str>) -> Vec<Vec<u8>> {
        files
            .into_iter()
            .map(|path| fs::read(self.0.join(path)).unwrap())
            .collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
