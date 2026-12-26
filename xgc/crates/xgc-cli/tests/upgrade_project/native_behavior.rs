//! DLL 只提供待复制的摘要绑定，离线检查不执行本机代码。

use super::{
    check, load_world, snapshot, status, write_current_manifest, Temp, MAIN_WORLD, OTHER_WORLD,
};
use serde_json::{json, Value as Json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use xgc_base::{sha256, EntityId};
use xgc_store::{
    load_prefab, resolve_prefab, save_world, PrefabDefinition, ProjectSession, WORLD_FORMAT_VERSION,
};
use xgc_world::{
    Component, ComponentData, ComponentId, EntityData, Name, Parent, PrefabFieldOverride,
    PrefabInstance, Transform, Value, WorldData,
};

const OLD: ComponentId = ComponentId(0x0801);
const TYPED: ComponentId = ComponentId(0x8000_0001);
const FLAT: &str = "Prefabs/flat.prefab.json";
const MIDDLE: &str = "Prefabs/middle.prefab.json";
const LEAF: &str = "Extras/leaf.prefab.json";
const FLAT_GUID: &str = "aaaaaaaa000000000000000000000000";
const MIDDLE_GUID: &str = "bbbbbbbb000000000000000000000000";
const LEAF_GUID: &str = "cccccccc000000000000000000000000";
const DESC: &str = "Plugins/test.json";
const LIB: &str = "Plugins/test.dll";
const DLL_BYTES: &[u8] = b"offline-only plugin fixture, not a PE image";

fn write_json(path: &Path, document: &Json) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, serde_json::to_vec_pretty(document).unwrap()).unwrap();
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    sha256(bytes)
        .unwrap()
        .into_iter()
        .fold(String::new(), |mut hex, byte| {
            write!(hex, "{byte:02x}").unwrap();
            hex
        })
}

fn fixture_map(root: &Path, registered_name: &str) -> PathBuf {
    let metadata = json!({
        "format_version": 1, "plugin_id": "test",
        "components": [{
            "id": TYPED.0, "name": "test.spinner", "summary": "迁移测试",
            "fields": [
                {"name": "speed", "default": 10.0, "doc": "速度"},
                {"name": "gain", "default": 3.0, "doc": "增益"}
            ],
            "behavior": {"callback_id": 1, "state_len": 0, "hooks": {
                "update": {"reads": ["local_yxz_degrees"], "writes": ["local_yxz_degrees"]}
            }}
        }]
    });
    let path = root.join(DESC);
    write_json(&path, &metadata);
    let metadata_bytes = fs::read(path).unwrap();
    fs::write(root.join(LIB), DLL_BYTES).unwrap();
    let map = root.join("map.json");
    write_json(
        &map,
        &json!({
            "format_version": 1,
            "native_plugins": [{
                "metadata": DESC, "library": LIB,
                "metadata_sha256": hex(&metadata_bytes), "library_sha256": hex(DLL_BYTES)
            }],
            "components": [{
                "registered_name": registered_name, "component": "test.spinner",
                "fields": [{"from": "old_speed", "to": "speed"}, {"from": "gain", "to": "gain"}]
            }]
        }),
    );
    map
}

fn row(id: u64, fields: &str) -> EntityData {
    EntityData {
        id: EntityId::from_raw(id),
        revision: 4,
        components: vec![
            ComponentData::from_component(&Name {
                value: format!("entity-{id}"),
            }),
            ComponentData::from_component(&Transform::default()),
            ComponentData {
                component: OLD,
                fields: vec![
                    ("registered_name".into(), Value::String("Spinner".into())),
                    ("fields".into(), Value::String(fields.into())),
                ],
            },
        ],
    }
}

fn fields_override(id: u64, fields: &str) -> PrefabFieldOverride {
    PrefabFieldOverride {
        source_id: EntityId::from_raw(id),
        component: OLD,
        field_path: "fields".into(),
        value: Value::String(fields.into()),
    }
}

fn write_v7_variant(path: &Path, base: &str, overrides: &[PrefabFieldOverride]) {
    write_json(
        path,
        &json!({"format_version": 7, "kind": "prefab", "payload": {
            "form": "variant", "base": format!("guid://{base}"), "overrides": overrides
        }}),
    );
}

fn source(root: &Path) -> (WorldData, WorldData) {
    let mut instance = row(4, r#"{"old_speed":[30.0]}"#);
    instance
        .components
        .push(ComponentData::from_component(&PrefabInstance {
            source: format!("guid://{LEAF_GUID}"),
            source_id: 42,
            root: true,
        }));
    let world = WorldData {
        revision: 17,
        next_id: 100,
        entities: vec![instance],
        ..WorldData::default()
    };
    write_json(
        &root.join(MAIN_WORLD),
        &json!({"format_version": 6, "kind": "world", "payload": world}),
    );
    save_world(&root.join(OTHER_WORLD), &WorldData::default()).unwrap();
    write_current_manifest(root, 150);

    let mut child = row(43, r#"{"old_speed":[11.0],"gain":[9.0]}"#);
    child
        .components
        .push(ComponentData::from_component(&Parent {
            entity: EntityId::from_raw(42),
        }));
    let flat = WorldData {
        revision: 3,
        next_id: 77,
        entities: vec![row(42, r#"{"old_speed":[32.0],"gain":[8.0]}"#), child],
        ..WorldData::default()
    };
    write_json(
        &root.join(FLAT),
        &json!({"format_version": 7, "kind": "prefab", "payload": {"form": "flat", "world": flat}}),
    );
    write_v7_variant(
        &root.join(MIDDLE),
        FLAT_GUID,
        &[
            fields_override(42, r#"{"old_speed":[32.0]}"#),
            PrefabFieldOverride {
                source_id: EntityId::from_raw(42),
                component: Name::ID,
                field_path: "value".into(),
                value: Value::String("middle".into()),
            },
        ],
    );
    write_v7_variant(
        &root.join(LEAF),
        MIDDLE_GUID,
        &[fields_override(43, r#"{"old_speed":[2.0]}"#)],
    );
    for (path, guid) in [(FLAT, FLAT_GUID), (MIDDLE, MIDDLE_GUID), (LEAF, LEAF_GUID)] {
        fs::write(
            root.join(format!("{path}.meta")),
            format!("(guid: {guid:?})"),
        )
        .unwrap();
    }
    // 这不是登记场景。它和旧日志都应作为原始字节复制，输出不能说它们已经升级。
    fs::copy(root.join(MAIN_WORLD), root.join("history.json")).unwrap();
    fs::write(
        root.join("journal.json"),
        r#"{"format_version":6,"kind":"journal","payload":{}}"#,
    )
    .unwrap();
    (world, flat)
}

fn migrate(source: &Path, output: &Path, dry: bool, map: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xgc"));
    command.arg("migrate").arg(source).arg(output);
    if let Some(map) = map {
        command.arg("--plugin-map").arg(map);
    }
    if dry {
        command.arg("--dry-run");
    }
    command.output().unwrap()
}

fn typed(speed: f64, gain: f64) -> ComponentData {
    ComponentData {
        component: TYPED,
        fields: vec![
            ("speed".into(), Value::F64(speed)),
            ("gain".into(), Value::F64(gain)),
        ],
    }
}

#[test]
fn world_and_nested_variants_share_typed_ids_and_keep_source_guids() {
    let temp = Temp::new();
    let original = temp.0.join("source");
    let output = temp.0.join("new-parent/published");
    let bundle = temp.0.join("bundle");
    let (mut world, mut flat) = source(&original);
    let map = fixture_map(&bundle, "Spinner");
    let before = snapshot(&original);
    let map_before = snapshot(&bundle);
    assert!(load_world(&original.join(MAIN_WORLD)).is_err());
    assert!(load_prefab(&original.join(FLAT)).is_err());
    assert!(load_prefab(&original.join(MIDDLE)).is_err());

    status(&migrate(&original, &output, true, Some(&map)), 0);
    assert!(!output.parent().unwrap().exists());
    let result = migrate(&original, &output, false, Some(&map));
    status(&result, 0);
    let note = String::from_utf8_lossy(&result.stderr);
    assert!(
        note.contains("独立快照、日志及烹饪世界若存在，仅原样复制"),
        "{note}"
    );
    status(&check(&output), 0);
    assert_eq!(snapshot(&original), before);
    assert_eq!(snapshot(&bundle), map_before);
    for unchanged in [OTHER_WORLD, "history.json", "journal.json"] {
        assert_eq!(
            fs::read(output.join(unchanged)).unwrap(),
            before[Path::new(unchanged)]
        );
    }
    assert_eq!(
        fs::read(output.join(DESC)).unwrap(),
        map_before[Path::new(DESC)]
    );
    assert_eq!(fs::read(output.join(LIB)).unwrap(), DLL_BYTES);
    let project = ProjectSession::open(&output).unwrap();
    assert_eq!(project.manifest().next_entity_id, 150);
    assert_eq!(project.manifest().native_plugins.len(), 1);

    let main = output.join(MAIN_WORLD);
    let document: Json = serde_json::from_slice(&fs::read(&main).unwrap()).unwrap();
    assert_eq!(document["format_version"], WORLD_FORMAT_VERSION);
    world.entities[0].components[2] = typed(30.0, 3.0);
    assert_eq!(load_world(&main).unwrap(), world);

    let catalog = xgc_asset::scan(&output.canonicalize().unwrap()).unwrap();
    let resolved = resolve_prefab(
        &output,
        &output.join(LEAF),
        project.project_components().registry(),
        |reference| catalog.resolve_unique(reference).map(Path::to_path_buf),
        |path| catalog.unique_reference_for_path(path),
        |path| Ok(fs::read(path)?),
    )
    .unwrap();
    assert_eq!(
        resolved.variant_source.as_deref(),
        Some(format!("guid://{LEAF_GUID}").as_str())
    );
    for (layer, path) in resolved.layers.iter().zip([LEAF, MIDDLE, FLAT]) {
        assert_eq!(layer.path, output.join(path).canonicalize().unwrap());
        assert_eq!(
            fs::read(output.join(format!("{path}.meta"))).unwrap(),
            before[Path::new(&format!("{path}.meta"))]
        );
    }
    assert_eq!(resolved.layers.len(), 3);
    flat.entities[0].components[2] = typed(32.0, 8.0);
    flat.entities[1].components[2] = typed(11.0, 9.0);
    assert_eq!(
        load_prefab(&output.join(FLAT)).unwrap(),
        PrefabDefinition::Flat {
            world: flat.clone()
        }
    );
    let PrefabDefinition::Variant {
        base, overrides, ..
    } = load_prefab(&output.join(MIDDLE)).unwrap()
    else {
        panic!("迁移没有保留变体")
    };
    assert_eq!(base, format!("guid://{FLAT_GUID}"));
    // 与基资产同值的 speed 仍落盘，旧整表覆盖遗漏的 gain 则恢复默认值。
    assert!(overrides.iter().any(|entry| entry.component == TYPED
        && entry.field_path == "speed"
        && entry.value == Value::F64(32.0)));
    assert!(overrides.iter().any(|entry| entry.component == TYPED
        && entry.field_path == "gain"
        && entry.value == Value::F64(3.0)));
    flat.entities[0].components[0] = ComponentData::from_component(&Name {
        value: "middle".into(),
    });
    flat.entities[0].components[2] = typed(32.0, 3.0);
    flat.entities[1].components[2] = typed(2.0, 3.0);
    assert_eq!(resolved.world, flat);
}

fn assert_rejected(root: &Path, output: &Path, map: Option<&Path>, expected: &str, subject: &str) {
    let before = snapshot(root);
    for dry in [true, false] {
        let result = migrate(root, output, dry, map);
        status(&result, 2);
        let text = String::from_utf8_lossy(&result.stderr);
        assert!(text.contains(expected) && text.contains(subject), "{text}");
        assert!(!output.parent().unwrap().exists());
        assert_eq!(snapshot(root), before);
    }
}

#[test]
fn rejects_missing_unknown_and_conflicting_bundle_before_staging() {
    let temp = Temp::new();
    let root = temp.0.join("source");
    let output = temp.0.join("new-parent/published");
    source(&root);
    let bundle = temp.0.join("bundle");
    assert_rejected(
        &root,
        &output,
        None,
        "[MIGRATE.PLUGIN_MAPPING_MISSING]",
        MAIN_WORLD,
    );
    let map = fixture_map(&bundle, "Unknown");
    assert_rejected(
        &root,
        &output,
        Some(&map),
        "[MIGRATE.PLUGIN_MAPPING_MISSING]",
        MAIN_WORLD,
    );
    let map = fixture_map(&bundle, "Spinner");
    fs::create_dir(root.join("Plugins")).unwrap();
    fs::write(root.join(LIB), b"existing unrelated content").unwrap();
    assert_rejected(&root, &output, Some(&map), "冲突，不能覆盖", LIB);
}

#[test]
fn rejects_invalid_v7_overrides_and_guid_chains_before_staging() {
    let temp = Temp::new();
    let root = temp.0.join("source");
    let output = temp.0.join("new-parent/published");
    source(&root);
    let map = fixture_map(&temp.0.join("bundle"), "Spinner");
    let entry = fields_override(43, "");
    let mut rebind = entry.clone();
    rebind.field_path = "registered_name".into();
    for (base, changes, error) in [
        (MIDDLE_GUID, vec![rebind], "不能重绑定 registered_name"),
        (
            MIDDLE_GUID,
            vec![fields_override(43, "not a RON table")],
            "[MIGRATE.PLUGIN_FIELD]",
        ),
        (
            MIDDLE_GUID,
            vec![entry.clone(), entry.clone()],
            "覆盖地址重复",
        ),
        (
            MIDDLE_GUID,
            vec![fields_override(44, "")],
            "没有这个来源 ID",
        ),
        (LEAF_GUID, vec![entry.clone()], "基资产链存在循环"),
        (
            "dddddddd000000000000000000000000",
            vec![entry],
            "找不到资产",
        ),
    ] {
        write_v7_variant(&root.join(LEAF), base, &changes);
        assert_rejected(&root, &output, Some(&map), error, "leaf.prefab.json");
    }
}
