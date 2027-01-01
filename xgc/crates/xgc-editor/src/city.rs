//! S6 的固定工程与编辑断言。按实体身份和反射路径操作，独立于窗口布局和控件文字。
use std::path::PathBuf;

use crate::properties::{Change, FieldTransaction};
use crate::EditorState;
use xgc_base::EntityId;
use xgc_reflect::{Component, Value};
use xgc_store::{
    save_project, save_world, ProjectContent, ProjectManifest, PROJECT_FORMAT_VERSION,
};
use xgc_world::{Camera, GlobalTransform, MeshRenderer, Name, Parent, Transform, World};

pub(crate) const ENTITIES: usize = 50_000;
pub(crate) const DISTRICTS: usize = 50;
const BUILDINGS: usize = 999;
pub(crate) const MESHES: usize = 2_000;
pub(crate) const SCENE: &str = "scenes/city.json";

pub(crate) struct Fixture {
    pub(crate) root: PathBuf,
    pub(crate) initial_hash: u64,
    pub(crate) targets: [EntityId; 2],
}

impl Fixture {
    pub(crate) fn write() -> Self {
        let mut world = World::new();
        let mut targets = Vec::new();
        for district in 0..DISTRICTS {
            let root = world.spawn((
                Name {
                    value: format!("district-{district:03}"),
                },
                Transform::default(),
            ));
            let parent = world.entity(root).unwrap();
            for building in 1..=BUILDINGS {
                if district == DISTRICTS - 1 && building == BUILDINGS {
                    break; // 最后一个位置留给相机，场景总数仍为 50,000。
                }
                let name = Name {
                    value: format!("building-{district:03}-{building:03}"),
                };
                let parent = Parent { entity: parent };
                if building % 25 == 3 {
                    let column = (building - 1) / 25;
                    world.spawn((
                        name,
                        parent,
                        GlobalTransform {
                            position: [
                                column as f32 * 2.0 - 39.0,
                                district as f32 * 2.0 - 49.0,
                                0.0,
                            ],
                            ..Default::default()
                        },
                        MeshRenderer {
                            model: "builtin://cube".into(),
                        },
                    ));
                } else {
                    let key = world.spawn((name, parent, Transform::default()));
                    if district == 0 && building <= 2 {
                        targets.push(world.entity(key).unwrap());
                    }
                }
            }
        }
        world.spawn((
            Name {
                value: "editor-camera".into(),
            },
            Camera::default(),
            GlobalTransform {
                position: [0.0, 0.0, 105.0],
                ..Default::default()
            },
        ));
        assert_eq!(world.len(), ENTITIES);
        assert_eq!(world.count::<Parent>(), ENTITIES - DISTRICTS - 1);
        assert_eq!(world.count::<MeshRenderer>(), MESHES);

        // PID 可能被 Windows 复用。每轮必须从独立目录写出项目，不能借用上一轮的产物。
        let parent = std::env::var_os("XGC_S6_OUTPUT_ROOT")
            .map_or_else(|| std::env::temp_dir().join("xgc-s6"), PathBuf::from);
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = parent.join(format!("project-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(parent).unwrap();
        std::fs::create_dir(&root).unwrap();
        save_world(&root.join(SCENE), &world.world_data()).unwrap();
        save_project(
            &root.join("project.xgc"),
            &ProjectManifest {
                format_version: PROJECT_FORMAT_VERSION,
                game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
                native_plugins: Vec::new(),
                name: "S6 Editor City".into(),
                next_entity_id: world.next_entity_id().raw(),
                scene_catalog: xgc_store::SceneCatalog::from_world_paths(SCENE, [SCENE]),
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
        Self {
            root,
            initial_hash: world.state_hash(),
            targets: targets.try_into().unwrap(),
        }
    }
}

// 只使用生产的检查器事务和历史。实窗焦点、消息次数与呈现必须另验。
fn name_field(state: &EditorState, entity: EntityId) -> FieldTransaction {
    assert_eq!(state.inspected(), Some(entity));
    FieldTransaction::begin(state, Some(entity), Name::ID.0, "value".into())
}

fn name(state: &EditorState, entity: EntityId) -> Value {
    state.world().get_field(entity, Name::ID, "value").unwrap()
}

#[test]
fn same_name_cannot_redirect_a_pending_city_edit() {
    let mut world = World::new();
    let [first, second] = std::array::from_fn(|_| {
        let key = world.spawn((
            Name {
                value: "building".into(),
            },
            Transform::default(),
        ));
        world.entity(key).unwrap()
    });
    let mut state = EditorState::new(world);
    let original = state.world().state_hash();
    state.select(Some(first));
    let mut pending = name_field(&state, first);
    state.select(Some(second));
    let adjust = || Change::Adjust(Value::String("buildingx".into()));
    assert!(pending.commit(&mut state, adjust()).is_err());
    assert_eq!(state.world().state_hash(), original);
    assert!(!state.can_undo() && !state.is_dirty());
    let mut active = name_field(&state, second);
    assert_eq!(active.commit(&mut state, adjust()).unwrap(), 1);
    assert_eq!(name(&state, first), Value::String("building".into()));
    assert_eq!(name(&state, second), Value::String("buildingx".into()));
    assert!(state.undo().unwrap());
    assert_eq!(state.world().state_hash(), original);
    assert!(active.commit(&mut state, adjust()).is_err());
    assert!(state.can_redo() && !state.can_undo() && !state.is_dirty());
}

fn edit_and_restore(mut state: EditorState, fixture: &Fixture) {
    assert_eq!(fixture.initial_hash, 0xac57_d14b_6fbf_aecc);
    assert_eq!(fixture.targets.map(EntityId::raw), [1, 2]);
    assert_eq!(state.world().state_hash(), fixture.initial_hash);
    assert_eq!(state.world().count::<Parent>(), 49_949);
    assert_eq!(state.world().count::<MeshRenderer>(), MESHES);

    // 先在 2 号实体预热一次，再交替对 1、2 号实体各执行五轮。
    let edited_hashes = [0x9ea9_4891_5baf_e634, 0xbaa1_2ac7_fbf7_365a];
    for round in 0..=10 {
        let index = (round + 1) % 2;
        let entity = fixture.targets[index];
        let other = fixture.targets[1 - index];
        let label = |id: EntityId| format!("building-000-{:03}", id.raw());
        let expected = |state: &EditorState, changed: bool| {
            let suffix = if changed { "x" } else { "" };
            let hash = if changed {
                edited_hashes[index]
            } else {
                fixture.initial_hash
            };
            assert_eq!(state.selected(), Some(entity));
            assert_eq!(state.inspected(), Some(entity));
            assert_eq!(state.world().len(), ENTITIES);
            assert_eq!(
                name(state, entity),
                Value::String(format!("{}{suffix}", label(entity)))
            );
            assert_eq!(name(state, other), Value::String(label(other)));
            assert_eq!(state.world().state_hash(), hash);
            assert_eq!(state.is_dirty(), changed);
            assert_eq!(state.can_undo(), changed);
            assert!(!state.is_playing());
        };
        assert_ne!(state.selected(), Some(entity));
        state.select(Some(entity));
        expected(&state, false);
        assert_eq!(state.can_redo(), round > 0);
        let mut field = name_field(&state, entity);
        let edit = || Change::Adjust(Value::String(format!("{}x", label(entity))));
        assert_eq!(field.commit(&mut state, edit()).unwrap(), 1);
        assert_eq!(field.commit(&mut state, edit()).unwrap(), 0);
        expected(&state, true);
        assert!(!state.can_redo());
        assert!(state.undo().unwrap());
        expected(&state, false);
        assert!(state.can_redo());
        assert!(state.redo().unwrap());
        expected(&state, true);
        assert!(!state.can_redo());
        assert!(state.undo().unwrap());
        expected(&state, false);
        assert!(state.can_redo());
    }
}

// 将场景数据、检查器事务与工程打开分开检查，区分磁盘、编辑和层级求解的差异。
fn read_scene(fixture: &Fixture) -> World {
    let data = xgc_store::load_world(&fixture.root.join(SCENE)).unwrap();
    let mut world = World::new();
    world.restore_world_data(&data).unwrap();
    assert_eq!(world.state_hash(), fixture.initial_hash);
    world
}

#[test]
#[ignore = "S6 五万实体反射回归，使用独立输出目录串行运行"]
fn city_50k_reflected_edits_and_history() {
    let fixture = Fixture::write();
    let world = read_scene(&fixture);
    edit_and_restore(EditorState::new(world), &fixture);
}

#[test]
#[ignore = "S6 五万实体工程打开与恢复，使用独立输出目录串行运行"]
fn city_50k_project_open_preserves_saved_meshes() {
    let fixture = Fixture::write();
    let snapshot = || {
        ["project.xgc", SCENE].map(|file| {
            let path = fixture.root.join(file);
            (
                std::fs::metadata(&path).unwrap().modified().unwrap(),
                std::fs::read(path).unwrap(),
            )
        })
    };
    let original = snapshot();
    let mut disk = read_scene(&fixture);
    let state = EditorState::open(&fixture.root).unwrap();
    let opened = state.world();
    let mut changed = 0;
    assert_eq!(opened.revision(), disk.revision());
    assert!(!state.is_dirty() && !state.can_undo() && !state.can_redo());
    for index in 0..ENTITIES as u64 {
        let id = EntityId::from_raw(index);
        assert_eq!(opened.entity_revision(id), disk.entity_revision(id));
        let key = disk.key(id).unwrap();
        if !disk.has::<MeshRenderer>(key) {
            continue;
        }
        let before = disk.get::<GlobalTransform>(key).unwrap().position;
        let after = opened
            .get::<GlobalTransform>(opened.key(id).unwrap())
            .unwrap()
            .position;
        if before != after {
            if changed == 0 {
                eprintln!("S6 mesh #{id}: {before:?} -> {after:?}");
            }
            changed += 1;
        }
    }
    let revision = disk.revision();
    xgc_sim::HierarchySystem::refresh_scene_globals(&mut disk);
    assert_eq!(disk.revision(), revision);
    let read_only = EditorState::load(&fixture.root, false).unwrap();
    eprintln!(
        "S6 saved={:016x} refreshed={:016x} opened={:016x} read_only={:016x} moved={changed}",
        fixture.initial_hash,
        disk.state_hash(),
        opened.state_hash(),
        read_only.world().state_hash()
    );
    assert!(snapshot() == original, "打开工程改变了工程文件或时间戳");
    assert_eq!(changed, 0, "组织父级下的网格不应因打开工程而移动");
    assert_eq!(disk.state_hash(), fixture.initial_hash);
    assert_eq!(read_only.world().state_hash(), fixture.initial_hash);
    assert_eq!(read_only.world().revision(), revision);
    assert!(!read_only.is_dirty());
    edit_and_restore(state, &fixture);
    assert_eq!(
        EditorState::open(&fixture.root)
            .unwrap()
            .world()
            .state_hash(),
        fixture.initial_hash
    );
    assert!(snapshot() == original, "未保存的操作改变了工程文件或时间戳");
}
