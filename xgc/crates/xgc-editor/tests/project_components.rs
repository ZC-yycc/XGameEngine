//! 已校验的声明为编辑器提供字段和组件列，不授予原生代码执行权限。

#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use xgc_base::{sha256, EntityId};
use xgc_editor::EditorState;
use xgc_host::native::NativePluginTrust;
use xgc_reflect::{Component, ComponentId, Value};
use xgc_store::{
    load_prefab, load_project, save_prefab, save_project, save_world, NativePluginDeclaration,
    NativePluginGrant, PrefabDefinition, ProjectContent, ProjectManifest, SceneCatalog,
    PROJECT_FORMAT_VERSION,
};
use xgc_world::{ComponentData, EntityData, Parent, PrefabInstance, WorldData};

const PROJECT: &str = "project.xgc";
const MAIN: &str = "scenes/main.json";
const OTHER: &str = "scenes/other.json";
const PREFAB: &str = "Prefabs/spinner.prefab.json";
const METADATA: &str = "Plugins/plugin.json";
const LIBRARY: &str = "Plugins/behaviors.dll";
const METADATA_BYTES: &[u8] = include_bytes!("../../../examples/behaviors-plugin/plugin.json");
// 如果编辑路径调用了系统加载器，这个文件不能被误当成可运行的插件。
const LIBRARY_BYTES: &[u8] = b"XGC metadata-only editor fixture, not a PE image";
const SPINNER: ComponentId = ComponentId(0x8000_0001);
const SPINNER_NAME: &str = "behaviors.spinner";
const MAIN_ENTITY: EntityId = EntityId::from_raw(1);
const OTHER_ENTITY: EntityId = EntityId::from_raw(2);

#[test]
fn project_entry_points_and_history_share_declared_components() {
    let fixture = Fixture::new();
    let mut editor = EditorState::open(&fixture.0).expect("带已校验声明的项目目录应可编辑");
    for (path, scene, entity, expected) in [
        (PROJECT, MAIN, MAIN_ENTITY, 75.0),
        (OTHER, OTHER, OTHER_ENTITY, -10.0),
    ] {
        let opened = EditorState::open(fixture.0.join(path)).unwrap();
        assert_eq!(opened.current_scene(), Some(scene));
        assert_speed(&opened, entity, expected);
    }
    assert_eq!(editor.current_scene(), Some(MAIN));
    assert!(editor
        .component_names()
        .iter()
        .any(|name| name == SPINNER_NAME));
    editor.select(Some(MAIN_ENTITY));
    let row = editor
        .inspector()
        .into_iter()
        .find(|row| row.id == SPINNER.0)
        .unwrap();
    assert_eq!(row.name, SPINNER_NAME);
    let [field] = row.fields.as_slice() else {
        panic!("Inspector 应只显示声明的 speed 字段");
    };
    assert_eq!(field.schema.name, "speed");
    assert_eq!(field.value, Value::F64(75.0));
    assert_eq!(field.schema.default, Value::F64(75.0));
    assert_eq!(field.schema.unit.as_deref(), Some("°/s"));
    assert_eq!(
        (field.schema.min, field.schema.max, field.schema.step),
        (Some(-720.0), Some(720.0), Some(5.0))
    );
    assert!(editor
        .edit_field(MAIN_ENTITY, SPINNER.0, "speed", Value::F64(721.0))
        .is_err());
    assert!(!editor.can_undo());
    assert!(!editor.is_dirty());

    // 不建检查点走单实体历史，显式检查点则走整世界历史。
    set_speed(&mut editor, MAIN_ENTITY, 125.0);
    assert!(editor.undo().unwrap());
    assert_speed(&editor, MAIN_ENTITY, 75.0);
    assert!(editor.redo().unwrap());
    assert_speed(&editor, MAIN_ENTITY, 125.0);
    editor.checkpoint();
    set_speed(&mut editor, MAIN_ENTITY, 210.0);
    assert!(editor.undo().unwrap());
    assert_speed(&editor, MAIN_ENTITY, 125.0);
    assert!(editor.redo().unwrap());
    assert_speed(&editor, MAIN_ENTITY, 210.0);
    assert_eq!(editor.selected(), Some(MAIN_ENTITY));

    let error = editor.open_scene(OTHER).unwrap_err();
    assert!(
        error.contains("Save pending changes before switching scenes"),
        "{error}"
    );
    assert_eq!(editor.current_scene(), Some(MAIN));
    editor.save().unwrap();
    let error = editor.open_scene("../unregistered.json").unwrap_err();
    assert!(error.contains("场景路径不合法"), "{error}");
    assert_eq!(editor.current_scene(), Some(MAIN));
    editor.open_scene(OTHER).unwrap();
    assert_eq!(editor.current_scene(), Some(OTHER));
    assert!(editor.selected().is_none());
    assert!(!editor.can_undo() && !editor.can_redo());
    assert_speed(&editor, OTHER_ENTITY, -10.0);
    set_speed(&mut editor, OTHER_ENTITY, -30.0);
    editor.save().unwrap();
    editor.open_scene(MAIN).unwrap();
    assert_speed(&editor, MAIN_ENTITY, 210.0);
    let reopened = EditorState::open(fixture.0.join(OTHER)).unwrap();
    assert_speed(&reopened, OTHER_ENTITY, -30.0);
}

#[test]
fn structural_prefab_apply_keeps_declared_columns_in_the_draft() {
    let fixture = Fixture::new();
    let mut editor = EditorState::open(&fixture.0).expect("带已校验声明的项目应可编辑预制体");
    let root = editor
        .instantiate_prefab_file(Path::new(PREFAB), None)
        .unwrap();
    assert_eq!(root.raw(), 10);
    assert_speed(&editor, root, 40.0);
    set_speed(&mut editor, root, 90.0);
    assert_eq!(editor.revert_selected_prefab().unwrap(), 1);
    assert_eq!(editor.selected(), Some(root));
    assert_speed(&editor, root, 40.0);
    editor.save().unwrap();

    let leaf = editor.spawn_entity("写回资产的叶节点").unwrap();
    assert_eq!(leaf.raw(), 11);
    editor.add_component(leaf, Parent::NAME).unwrap();
    editor
        .edit_field(leaf, Parent::ID.0, "entity", Value::Entity(root.raw()))
        .unwrap();
    editor.add_component(leaf, SPINNER_NAME).unwrap();
    assert_speed(&editor, leaf, 75.0);
    set_speed(&mut editor, leaf, 135.0);
    editor.select(Some(root));
    let saved = [MAIN, OTHER].map(|path| fixture.read(path));
    let draft = editor.world().world_data();

    // 新增来源关联要重建草稿，场景和新增叶节点都有声明列，不能由纯内建世界接手。
    assert_eq!(editor.apply_selected_prefab().unwrap(), 2);
    assert_speed(&editor, MAIN_ENTITY, 75.0);
    assert_speed(&editor, leaf, 135.0);
    let link = editor
        .world()
        .get::<PrefabInstance>(editor.world().key(leaf).unwrap())
        .unwrap();
    assert_eq!(link.source_id, 12);
    assert_eq!(
        load_project(&fixture.0.join(PROJECT))
            .unwrap()
            .next_entity_id,
        13
    );
    let asset = load_prefab(&fixture.0.join(PREFAB))
        .unwrap()
        .into_flat()
        .unwrap();
    let published = asset
        .entities
        .iter()
        .find(|row| row.id.raw() == 12)
        .unwrap();
    assert!(published.components.contains(&spinner(Some(135.0))));
    let applied = editor.world().world_data();
    assert!(editor.undo().unwrap());
    assert_eq!(editor.world().world_data(), draft);
    assert!(editor.redo().unwrap());
    assert_eq!(editor.world().world_data(), applied);
    assert_eq!([MAIN, OTHER].map(|path| fixture.read(path)), saved);
}

#[test]
fn structural_apply_rejects_changed_declaration_before_reading_other_scenes() {
    let fixture = Fixture::new();
    let mut editor = EditorState::open(&fixture.0).unwrap();
    let root = editor
        .instantiate_prefab_file(Path::new(PREFAB), None)
        .unwrap();
    editor.save().unwrap();
    let leaf = editor.spawn_entity("待写回的叶节点").unwrap();
    editor.add_component(leaf, Parent::NAME).unwrap();
    editor
        .edit_field(leaf, Parent::ID.0, "entity", Value::Entity(root.raw()))
        .unwrap();
    editor.select(Some(root));

    // 新声明仍能打开项目，但已有草稿不能通过重开清单更换自己的校验基准。
    let replacement = fixture.replace_library_declaration();
    assert!(EditorState::open(&fixture.0).is_ok());
    fs::write(fixture.0.join(OTHER), b"invalid world").unwrap();

    let draft = editor.world().world_data();
    let paths = [PROJECT, MAIN, OTHER, PREFAB, METADATA, LIBRARY, replacement];
    let before = paths.map(|path| fixture.read(path));
    let error = editor.apply_selected_prefab().unwrap_err();
    assert!(error.contains("native_plugins 声明已变"), "{error}");
    assert_eq!(editor.world().world_data(), draft);
    assert_eq!(editor.selected(), Some(root));
    assert!(editor.is_dirty() && editor.can_undo() && !editor.can_redo());
    assert_eq!(paths.map(|path| fixture.read(path)), before);
}

#[test]
fn exported_draft_value_apply_rejects_changed_plugin_declaration() {
    let fixture = Fixture::new();
    let mut editor = EditorState::open(&fixture.0).unwrap();
    let root = editor
        .instantiate_prefab_file(Path::new(PREFAB), None)
        .unwrap();
    let export = "export.json";
    editor.save_as(fixture.0.join(export)).unwrap();
    assert!(editor.current_scene().is_none());
    assert!(editor.project_root().is_some());
    assert_speed(&editor, root, 40.0);
    set_speed(&mut editor, root, 235.0);

    // 另存只解除场景登记。值 Apply 仍会写项目资产，旧草稿的声明不能随清单更新。
    let replacement = fixture.replace_library_declaration();
    assert!(EditorState::open(&fixture.0).is_ok());
    let draft = editor.world().world_data();
    let paths = [
        PROJECT,
        MAIN,
        OTHER,
        PREFAB,
        export,
        METADATA,
        LIBRARY,
        replacement,
    ];
    let before = paths.map(|path| fixture.read(path));

    let error = editor.apply_selected_prefab().unwrap_err();
    assert!(error.contains("native_plugins 声明已变"), "{error}");
    assert_eq!(editor.world().world_data(), draft);
    assert_eq!(editor.selected(), Some(root));
    assert!(editor.is_dirty() && editor.can_undo() && !editor.can_redo());
    assert_eq!(paths.map(|path| fixture.read(path)), before);
}

#[test]
fn play_is_rejected_before_input_and_authoring_keeps_existing_write_guards() {
    let fixture = Fixture::new();
    let mut editor = EditorState::open(&fixture.0).expect("声明不是拒绝编辑的理由");
    let mut stale = EditorState::open(fixture.0.join(MAIN)).unwrap();
    editor.select(Some(MAIN_ENTITY));
    set_speed(&mut editor, MAIN_ENTITY, 110.0);
    set_speed(&mut stale, MAIN_ENTITY, 120.0);
    let draft = editor.world().world_data();
    let paths = [PROJECT, MAIN, OTHER, PREFAB, METADATA, LIBRARY];
    let before = paths.map(|path| fixture.read(path));
    let lock = fixture.0.join(".xgc-project.lock");
    fs::remove_file(&lock).unwrap();

    // 清单的输入文件不存在，授权拒绝必须更早，也不能触碰编辑态或磁盘。
    let grant = fixture_grant();
    let wrong = format!("{}:{}", hex_digest(LIBRARY_BYTES), "0".repeat(64))
        .parse()
        .unwrap();
    for (grants, diagnostic) in [
        (&[][..], "缺少授权"),
        (&[wrong][..], "多余授权"),
        (&[grant, grant][..], "授权重复"),
        (&[grant, wrong][..], "多余授权"),
    ] {
        // SAFETY: 这些许可仅覆盖本测试创建的固定非 PE 字节。
        let trust = unsafe { NativePluginTrust::from_explicit_grants(grants) };
        let error = editor.play(trust).unwrap_err();
        assert!(
            error.contains("Native plugin trust check failed in Play")
                && error.contains(diagnostic),
            "{error}"
        );
        assert!(
            !error.contains("输入映射") && !error.contains("装载原生插件"),
            "{error}"
        );
    }
    assert!(!editor.is_playing());
    assert!(editor.is_dirty() && editor.can_undo() && !editor.can_redo());
    assert_eq!(editor.selected(), Some(MAIN_ENTITY));
    assert_eq!(editor.world().world_data(), draft);
    assert_eq!(paths.map(|path| fixture.read(path)), before);
    assert!(!lock.exists());

    editor.save().unwrap();
    let saved = paths.map(|path| fixture.read(path));
    let error = stale.save().unwrap_err();
    assert!(error.contains("外部修改"), "{error}");
    assert!(stale.is_dirty());
    assert_speed(&stale, MAIN_ENTITY, 120.0);
    let error = stale.save_as(fixture.0.join(OTHER)).unwrap_err();
    assert!(error.contains("已登记场景"), "{error}");
    assert_eq!(paths.map(|path| fixture.read(path)), saved);

    fs::write(fixture.0.join(LIBRARY), b"changed after opening").unwrap();
    let draft = stale.world().world_data();
    let before = paths.map(|path| fixture.read(path));
    let error = stale.spawn_entity("不能领号").unwrap_err();
    assert!(error.contains("native_plugins.library_sha256"), "{error}");
    assert_eq!(stale.world().world_data(), draft);
    assert_eq!(paths.map(|path| fixture.read(path)), before);
}

#[test]
fn play_only_loads_after_input_and_rechecks_declaration_and_bytes() {
    let fixture = Fixture::new();
    let mut editor = EditorState::open(&fixture.0).unwrap();
    let grants = [fixture_grant()];
    // SAFETY: 这是本测试自己写入的非 PE 夹具，不执行外来代码。
    let trust = unsafe { NativePluginTrust::from_explicit_grants(&grants) };
    let draft = editor.world().world_data();
    let error = editor.play(trust).unwrap_err();
    assert!(
        error.contains("读取项目输入映射失败") && !error.contains("装载原生插件"),
        "{error}"
    );

    fs::create_dir(fixture.0.join("Config")).unwrap();
    let input = fixture.0.join("Config/missing.ron");
    fs::write(&input, "broken input").unwrap();
    let error = editor.play(trust).unwrap_err();
    assert!(
        error.contains("missing.ron") && !error.contains("装载原生插件"),
        "{error}"
    );
    fs::write(input, "InputMap()").unwrap();
    let error = editor.play(trust).unwrap_err();
    assert!(error.contains("装载原生插件失败"), "{error}");
    assert!(!editor.is_playing());
    assert_eq!(editor.world().world_data(), draft);

    fs::write(fixture.0.join(LIBRARY), b"modified after open").unwrap();
    let error = editor.play(trust).unwrap_err();
    assert!(error.contains("native_plugins.library_sha256"), "{error}");
    fs::write(fixture.0.join(LIBRARY), LIBRARY_BYTES).unwrap();
    fixture.replace_library_declaration();
    let error = editor.play(trust).unwrap_err();
    assert!(error.contains("native_plugins 声明已变"), "{error}");
    assert!(!editor.is_playing());
    assert_eq!(editor.world().world_data(), draft);
}

#[test]
fn detached_world_never_inherits_project_execution_permission() {
    let fixture = Fixture::new();
    let mut editor = EditorState::open(&fixture.0).unwrap();
    editor.save_as(fixture.0.join("draft.json")).unwrap();
    assert_eq!(editor.current_scene(), None);
    assert!(editor.project_root().is_some());
    let grants = [fixture_grant()];
    // SAFETY: 摘要只指向测试的非 PE 夹具。
    let trust = unsafe { NativePluginTrust::from_explicit_grants(&grants) };
    let before = fixture.read("draft.json");
    let error = editor.play(trust).unwrap_err();
    assert!(
        error.contains("Unregistered scenes cannot run native plugins in Play"),
        "{error}"
    );
    assert!(!editor.is_playing());
    assert_eq!(fixture.read("draft.json"), before);

    let error = EditorState::demo().play(trust).unwrap_err();
    assert!(error.contains("多余授权"), "{error}");
}

fn fixture_grant() -> NativePluginGrant {
    format!(
        "{}:{}",
        hex_digest(LIBRARY_BYTES),
        hex_digest(METADATA_BYTES)
    )
    .parse()
    .unwrap()
}

fn set_speed(editor: &mut EditorState, entity: EntityId, speed: f64) {
    editor
        .edit_field(entity, SPINNER.0, "speed", Value::F64(speed))
        .unwrap();
}

fn assert_speed(editor: &EditorState, entity: EntityId, speed: f64) {
    assert_eq!(
        editor.world().get_field(entity, SPINNER, "speed"),
        Some(Value::F64(speed))
    );
}

fn spinner(speed: Option<f64>) -> ComponentData {
    ComponentData {
        component: SPINNER,
        fields: speed
            .map(|speed| vec![("speed".into(), Value::F64(speed))])
            .unwrap_or_default(),
    }
}

fn document(id: EntityId, speed: Option<f64>) -> WorldData {
    WorldData {
        next_id: 10,
        entities: vec![EntityData {
            components: vec![spinner(speed)],
            ..EntityData::new(id)
        }],
        ..WorldData::default()
    }
}

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let fixture = Self(std::env::temp_dir().join(format!(
            "xgc-editor-project-components-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )));
        fs::create_dir(&fixture.0).unwrap();
        fs::create_dir(fixture.0.join("Plugins")).unwrap();
        fs::write(fixture.0.join(METADATA), METADATA_BYTES).unwrap();
        fs::write(fixture.0.join(LIBRARY), LIBRARY_BYTES).unwrap();
        save_world(&fixture.0.join(MAIN), &document(MAIN_ENTITY, None)).unwrap();
        save_world(&fixture.0.join(OTHER), &document(OTHER_ENTITY, Some(-10.0))).unwrap();
        save_prefab(
            &fixture.0.join(PREFAB),
            &PrefabDefinition::Flat {
                world: document(EntityId::from_raw(3), Some(40.0)),
            },
        )
        .unwrap();
        save_project(
            &fixture.0.join(PROJECT),
            &ProjectManifest {
                format_version: PROJECT_FORMAT_VERSION,
                game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
                name: "组件目录".into(),
                next_entity_id: 10,
                scene_catalog: SceneCatalog::from_world_paths(MAIN, [MAIN, OTHER]),
                content: ProjectContent {
                    models: "Resources".into(),
                    textures: "Resources".into(),
                    audio: "Resources".into(),
                    shaders: None,
                    prefabs: "Prefabs".into(),
                    scripts: "Scripts".into(),
                },
                search_paths: Vec::new(),
                input: Some("Config/missing.ron".into()),
                render: Default::default(),
                quality: Default::default(),
                layers: Default::default(),
                native_plugins: vec![NativePluginDeclaration {
                    metadata: METADATA.into(),
                    library: LIBRARY.into(),
                    metadata_sha256: hex_digest(METADATA_BYTES),
                    library_sha256: hex_digest(LIBRARY_BYTES),
                }],
            },
        )
        .unwrap();
        fixture
    }

    fn replace_library_declaration(&self) -> &'static str {
        let replacement = "Plugins/replacement.dll";
        fs::write(self.0.join(replacement), LIBRARY_BYTES).unwrap();
        let path = self.0.join(PROJECT);
        let mut manifest = load_project(&path).unwrap();
        manifest.native_plugins[0].library = replacement.into();
        save_project(&path, &manifest).unwrap();
        replacement
    }

    fn read(&self, path: &str) -> Vec<u8> {
        fs::read(self.0.join(path)).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn hex_digest(bytes: &[u8]) -> String {
    sha256(bytes)
        .unwrap()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
