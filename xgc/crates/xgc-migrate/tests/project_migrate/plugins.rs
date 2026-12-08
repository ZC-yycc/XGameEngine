use super::{entity, scene, staging_of, standard_project, write};
use std::fs;
use xgc_migrate::{check_old_project, migrate_old_project, ProjectMigrationError};

fn attached(entity_id: u64, entries: &str) -> String {
    entity(entity_id).replace("entries: []", &format!("entries: [{entries}]"))
}

fn rust_attachment(id: u64, name: &str, fields: &str) -> String {
    format!("(identity: (id: {id}), data: Rust(registered_name: {name:?}, fields: {fields}))")
}

#[test]
fn missing_plugin_mapping_reports_old_scene_and_prefab_attachment_ids() {
    let (root, out) = standard_project("missing-plugins");
    let spinner = attached(42, &rust_attachment(3, "Spinner", "None"));
    let bobber = attached(73, &rust_attachment(4, "Bobber", "None"));
    let old_scene = scene(&spinner);
    let old_prefab = scene(&bobber);
    write(&root, "Scenes/a.ron", &old_scene);
    write(&root, "Prefabs/P.prefab.ron", &old_prefab);
    // 源输入仍可体检，是否能映射只由转换入口决定。
    let check = check_old_project(&root).unwrap();
    assert!(!check.has_problems(), "{}", check.render());

    for dry_run in [true, false] {
        let error = migrate_old_project(&root, &out, dry_run).unwrap_err();
        let ProjectMigrationError::Problems(problems) = error else {
            panic!("缺少映射是项目内容问题：{error}");
        };
        for (file, entity, attachment, registered_name) in [
            ("Scenes/a.ron", "实体 42", "附件 3", "Spinner"),
            ("Prefabs/P.prefab.ron", "实体 73", "附件 4", "Bobber"),
        ] {
            assert!(
                problems.iter().any(|problem| {
                    [
                        "[MIGRATE.PLUGIN_MAPPING_MISSING]",
                        file,
                        entity,
                        attachment,
                        registered_name,
                    ]
                    .iter()
                    .all(|text| problem.contains(text))
                }),
                "{problems:?}"
            );
        }
        assert!(!out.exists());
        assert!(!staging_of(&out).exists());
        assert_eq!(
            fs::read_to_string(root.join("Scenes/a.ron")).unwrap(),
            old_scene
        );
        assert_eq!(
            fs::read_to_string(root.join("Prefabs/P.prefab.ron")).unwrap(),
            old_prefab
        );
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn rejects_output_inside_old_project_in_both_modes() {
    let (root, _) = standard_project("overlap");
    let out = root.join("missing/converted");
    for dry_run in [true, false] {
        let error = migrate_old_project(&root, &out, dry_run).unwrap_err();
        assert!(
            error.to_string().contains("[MIGRATE.OUTPUT_OVERLAP]"),
            "{error}"
        );
        assert!(!root.join("missing").exists());
    }
    fs::remove_dir_all(root).unwrap();
}

#[cfg(windows)]
mod windows {
    use super::*;
    use serde_json::{json, Value as Json};
    use std::path::Path;
    use xgc_base::EntityId;
    use xgc_migrate::{migrate_old_project_with_plugins, PluginMigration};
    use xgc_store::{load_prefab, ProjectSession};
    use xgc_world::{ComponentId, PrefabInstance, Value};

    const SPINNER: ComponentId = ComponentId(0x8000_002a);
    const BOBBER: ComponentId = ComponentId(0x8000_002b);
    const METADATA: &str = "Plugins/sample.json";
    const LIBRARY: &str = "Plugins/sample.dll";
    // 有合法摘要但不是 PE，证明迁移和回读用组件目录，不执行 DLL。
    const DLL: &str = "not a PE image";

    fn hex(bytes: &[u8]) -> String {
        xgc_base::sha256(bytes)
            .unwrap()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn plugin_mapping(root: &Path) -> PluginMigration {
        let input = root.join("MigrationInputs");
        let metadata = json!({
            "format_version": 1,
            "plugin_id": "fixture",
            "components": [
                {
                    "id": SPINNER.0, "name": "fixture.spinner", "summary": "旋转",
                    "fields": [
                        {"name": "speed", "default": 60.0, "doc": "速度"},
                        {"name": "phase", "default": 0.25, "doc": "相位"}
                    ],
                    "behavior": {"callback_id": 1, "state_len": 0, "hooks": {"update": {"reads": [], "writes": []}}}
                },
                {
                    "id": BOBBER.0, "name": "fixture.bobber", "summary": "浮动",
                    "fields": [{"name": "amplitude", "default": 1.5, "doc": "振幅"}],
                    "behavior": {"callback_id": 2, "state_len": 0, "hooks": {"update": {"reads": [], "writes": []}}}
                }
            ]
        }).to_string();
        write(&input, METADATA, &metadata);
        write(&input, LIBRARY, DLL);
        write(&input, "plugin-map.json", &json!({
            "format_version": 1,
            "native_plugins": [{
                "metadata": METADATA, "library": LIBRARY,
                "metadata_sha256": hex(metadata.as_bytes()), "library_sha256": hex(DLL.as_bytes())
            }],
            "components": [
                {"registered_name": "Spinner", "component": "fixture.spinner", "fields": [{"from": "old_speed", "to": "speed"}]},
                {"registered_name": "SpinnerAlias", "component": "fixture.spinner", "fields": []},
                {"registered_name": "Bobber", "component": "fixture.bobber", "fields": []}
            ]
        }).to_string());
        PluginMigration::open(&input.join("plugin-map.json")).unwrap()
    }

    #[test]
    fn opens_mapped_scene_and_prefab_with_two_dynamic_attachments_and_remapped_ids() {
        let (root, out) = standard_project("plugin-publish");
        let plugins = plugin_mapping(&root);
        let entries = [
            rust_attachment(3, "Spinner", r#"Some({"old_speed": F32(75.25)})"#),
            rust_attachment(4, "Bobber", "None"),
        ]
        .join(",");
        let instance = attached(42, &entries).replace(
            "prefab: None",
            r#"prefab: Some((source: "Prefabs/P.prefab.ron", source_id: (73), is_root: true))"#,
        );
        let scene_source = scene(&instance);
        let prefab_source = scene(&attached(73, &rust_attachment(9, "Spinner", "None")));
        write(&root, "Scenes/a.ron", &scene_source);
        write(&root, "Prefabs/P.prefab.ron", &prefab_source);
        super::super::write_meta(&root, "Prefabs/P.prefab.ron", "1234abcd");

        let dry = migrate_old_project_with_plugins(&root, &out, true, Some(&plugins)).unwrap();
        assert_eq!(dry.copied_files, 7);
        assert!(!out.exists());
        assert!(!staging_of(&out).exists());
        let published =
            migrate_old_project_with_plugins(&root, &out, false, Some(&plugins)).unwrap();
        assert_eq!(
            dry.render().replace("（dry-run，未写盘）", ""),
            published.render()
        );

        let session = ProjectSession::open(&out).unwrap();
        assert_eq!(session.manifest().native_plugins, plugins.declarations());
        let mut world = session.project_components().create_world();
        world
            .restore_world_data(&session.load_entry().unwrap())
            .unwrap();
        let entity = EntityId::from_raw(1);
        assert_eq!(
            world
                .f32_attachments()
                .map(|(entity, component, _)| (entity, component))
                .collect::<Vec<_>>(),
            [(entity, SPINNER), (entity, BOBBER)]
        );
        assert_eq!(
            world.get_field(entity, SPINNER, "speed"),
            Some(Value::F64(75.25))
        );
        assert_eq!(
            world.get_field(entity, SPINNER, "phase"),
            Some(Value::F64(0.25))
        );
        assert_eq!(
            world.get_field(entity, BOBBER, "amplitude"),
            Some(Value::F64(1.5))
        );
        let key = world.key(entity).unwrap();
        let link = world.get::<PrefabInstance>(key).unwrap();
        assert_eq!(link.source, "guid://1234abcd");
        assert_eq!(link.source_id, 3);
        assert!(link.root);

        let prefab = load_prefab(&out.join("Prefabs/P.prefab.json"))
            .unwrap()
            .into_flat()
            .unwrap();
        world.restore_world_data(&prefab).unwrap();
        assert_eq!(
            world.get_field(EntityId::from_raw(3), SPINNER, "speed"),
            Some(Value::F64(60.0))
        );
        assert_eq!(session.manifest().next_entity_id, 4);
        assert_eq!(prefab.next_id, 4);
        let ids: Json =
            serde_json::from_slice(&fs::read(out.join("entity-id-map.json")).unwrap()).unwrap();
        assert_eq!(ids["files"][0]["ids"]["42"], "1");
        assert_eq!(ids["files"][2]["ids"]["73"], "3");
        for artifact in [METADATA, LIBRARY] {
            assert_eq!(
                fs::read(out.join(artifact)).unwrap(),
                fs::read(root.join("MigrationInputs").join(artifact)).unwrap()
            );
        }
        assert_eq!(
            fs::read_to_string(root.join("Scenes/a.ron")).unwrap(),
            scene_source
        );
        assert_eq!(
            fs::read_to_string(root.join("Prefabs/P.prefab.ron")).unwrap(),
            prefab_source
        );
        drop(session);
        drop(plugins);
        fs::remove_dir_all(out).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn mapped_fields_and_repeated_targets_fail_with_old_attachment_locations() {
        let (root, out) = standard_project("bad-plugins");
        let plugins = plugin_mapping(&root);
        let entities = [
            attached(
                42,
                &rust_attachment(3, "Spinner", r#"Some({"old_speed": F64(75.25)})"#),
            ),
            attached(
                43,
                &[
                    rust_attachment(6, "Spinner", "None"),
                    rust_attachment(7, "SpinnerAlias", "None"),
                ]
                .join(","),
            ),
            attached(44, &rust_attachment(8, "NotMapped", "None")),
        ]
        .join(",");
        write(&root, "Scenes/a.ron", &scene(&entities));
        for dry_run in [true, false] {
            let error =
                migrate_old_project_with_plugins(&root, &out, dry_run, Some(&plugins)).unwrap_err();
            let ProjectMigrationError::Problems(problems) = error else {
                panic!("应报告附件问题：{error}");
            };
            for (tag, located) in [
                ("[MIGRATE.PLUGIN_FIELD]", "实体 42 附件 3 Rust \"Spinner\""),
                (
                    "[MIGRATE.PLUGIN_TARGET_DUPLICATE]",
                    "实体 43 附件 7 Rust \"SpinnerAlias\"",
                ),
                (
                    "[MIGRATE.PLUGIN_MAPPING_MISSING]",
                    "实体 44 附件 8 Rust \"NotMapped\"",
                ),
            ] {
                assert!(
                    problems
                        .iter()
                        .any(|problem| problem.contains("Scenes/a.ron")
                            && problem.contains(located)
                            && problem.contains(tag)),
                    "{problems:?}"
                );
            }
            assert!(!out.exists());
            assert!(!staging_of(&out).exists());
        }
        drop(plugins);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn artifact_must_not_replace_a_copied_project_file() {
        let (root, out) = standard_project("plugin-file-conflict");
        let plugins = plugin_mapping(&root);
        let new_project = fs::read_to_string(root.join("project.ron"))
            .unwrap()
            .replace("search_paths: []", "search_paths: [\"Plugins\"]");
        write(&root, "project.ron", &new_project);
        write(&root, "Plugins/SAMPLE.DLL", "源工程同名文件");
        for dry_run in [true, false] {
            let error =
                migrate_old_project_with_plugins(&root, &out, dry_run, Some(&plugins)).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("Plugins/sample.dll 与项目路径冲突"),
                "{error}"
            );
            assert!(!out.exists());
            assert!(!staging_of(&out).exists());
            assert_eq!(
                fs::read_to_string(root.join("Plugins/SAMPLE.DLL")).unwrap(),
                "源工程同名文件"
            );
        }
        drop(plugins);
        fs::remove_dir_all(root).unwrap();
    }
}
