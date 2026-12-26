use std::fs;

use super::{check, manifest, snapshot, Temp, MAIN_WORLD, OTHER_WORLD};
use xgc_base::EntityId;
use xgc_reflect::{Component, Value};
use xgc_store::{save_prefab, save_project, save_world, PrefabDefinition};
use xgc_world::{MeshRenderer, Name, Parent, PrefabFieldOverride, PrefabInstance, World};

#[test]
fn checks_variant_sources_and_assets_without_counting_inherited_ids_as_owned() {
    const BASE: &str = "Extras/base.PREFAB.JSON";
    const MIDDLE: &str = "Extras/middle.prefab.json";
    const VARIANT: &str = "Prefabs/variant.prefab.json";
    const BASE_GUID: &str = "11111111111111111111111111111111";
    const MIDDLE_GUID: &str = "22222222222222222222222222222222";
    const VARIANT_GUID: &str = "33333333333333333333333333333333";
    const MODEL: &str = "Resources/variant.glb";
    let temp = Temp::new("variants");
    let root = &temp.0;
    let mut manifest = manifest(root);
    manifest.input = None;
    save_project(&root.join("project.xgc"), &manifest).unwrap();

    let mut base = World::new();
    base.reserve_entity_ids(100);
    base.spawn((Name::default(),));
    base.spawn((
        Parent {
            entity: EntityId::from_raw(100),
        },
        MeshRenderer::default(),
    ));
    let variant = PrefabDefinition::Variant {
        structure: vec![],
        base: format!("guid://{MIDDLE_GUID}"),
        overrides: vec![PrefabFieldOverride {
            source_id: EntityId::from_raw(101),
            component: MeshRenderer::ID,
            field_path: "model".into(),
            value: Value::String(MODEL.into()),
        }],
    };
    for (path, guid, asset) in [
        (
            BASE,
            BASE_GUID,
            PrefabDefinition::Flat {
                world: base.world_data(),
            },
        ),
        (
            MIDDLE,
            MIDDLE_GUID,
            PrefabDefinition::Variant {
                structure: vec![],
                base: format!("guid://{BASE_GUID}"),
                overrides: Vec::new(),
            },
        ),
        (VARIANT, VARIANT_GUID, variant),
    ] {
        save_prefab(&root.join(path), &asset).unwrap();
        fs::write(
            root.join(format!("{path}.meta")),
            format!("(guid: {guid:?})"),
        )
        .unwrap();
    }
    fs::create_dir(root.join("Resources")).unwrap();
    fs::write(root.join(MODEL), "模型内容无需执行或载入").unwrap();

    let mut world = World::new();
    let variant = format!("guid://{VARIANT_GUID}");
    world.spawn((PrefabInstance {
        source: variant.clone(),
        source_id: 100,
        root: true,
    },));
    world.spawn((
        PrefabInstance {
            source: variant,
            source_id: 101,
            root: false,
        },
        Parent {
            entity: EntityId::from_raw(0),
        },
    ));
    save_world(&root.join(MAIN_WORLD), &world.world_data()).unwrap();
    save_world(&root.join(OTHER_WORLD), &World::new().world_data()).unwrap();
    let before = snapshot(root);
    let text = String::from_utf8(check(root, 0).stdout).unwrap();
    assert!(
        text.contains("scenes=2 entities=2 prefabs=3 scripts=0 assets=3 problems=0"),
        "{text}"
    );
    assert_eq!(snapshot(root), before);

    let meta = root.join(format!("{VARIANT}.meta"));
    let original_meta = fs::read(&meta).unwrap();
    fs::remove_file(&meta).unwrap();
    let before = snapshot(root);
    let text = String::from_utf8(check(root, 2).stdout).unwrap();
    assert!(
        text.lines().any(|line| line.contains("[prefab.parse]")
            && line.contains("variant.prefab.json")
            && line.contains("没有可用的 GUID")),
        "{text}"
    );
    assert_eq!(snapshot(root), before);
    fs::write(&meta, &original_meta).unwrap();

    let duplicate_meta = root.join("Prefabs/other.prefab.json.meta");
    fs::write(&duplicate_meta, &original_meta).unwrap();
    let before = snapshot(root);
    let text = String::from_utf8(check(root, 2).stdout).unwrap();
    assert!(
        text.lines().any(|line| line.contains("[prefab.parse]")
            && line.contains("variant.prefab.json")
            && line.contains("GUID")),
        "{text}"
    );
    assert_eq!(snapshot(root), before);
    fs::remove_file(duplicate_meta).unwrap();

    fs::remove_file(root.join(MODEL)).unwrap();
    let before = snapshot(root);
    let text = String::from_utf8(check(root, 2).stdout).unwrap();
    assert!(
        text.lines().any(|line| line.contains("[asset.missing]")
            && line.contains("variant.prefab.json 实体 101")
            && line.contains(MODEL)),
        "{text}"
    );
    assert_eq!(snapshot(root), before);

    save_prefab(
        &root.join(MIDDLE),
        &PrefabDefinition::Variant {
            structure: vec![],
            base: format!("guid://{VARIANT_GUID}"),
            overrides: Vec::new(),
        },
    )
    .unwrap();
    let before = snapshot(root);
    let text = String::from_utf8(check(root, 2).stdout).unwrap();
    assert!(
        text.contains("[prefab.parse]") && text.contains("基资产链存在循环"),
        "{text}"
    );
    assert_eq!(snapshot(root), before);
}

#[test]
fn composition_checks_source_ownership_and_watermark_before_publishing() {
    use xgc_store::{NestedPrefab, PrefabOp};
    let fixture = Temp::new("nested-watermark");
    let root = &fixture.0;
    let mut manifest = manifest(root);
    manifest.input = None;
    save_project(&root.join("project.xgc"), &manifest).unwrap();
    let mut scene = World::new();
    let guid = "guid://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    scene.spawn((PrefabInstance {
        source: guid.into(),
        source_id: 20,
        root: true,
    },));
    save_world(&root.join(MAIN_WORLD), &scene.world_data()).unwrap();
    save_world(&root.join(OTHER_WORLD), &World::new().world_data()).unwrap();
    let base = "guid://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let top = "Prefabs/top.prefab.json";
    let bottom = "Extras/child.prefab.json";
    let mut w = World::new();
    w.reserve_entity_ids(20);
    w.spawn((Name::default(),));
    save_prefab(
        &root.join(bottom),
        &PrefabDefinition::Flat {
            world: w.world_data(),
        },
    )
    .unwrap();
    for (path, reference) in [(top, guid), (bottom, base)] {
        fs::write(
            root.join(format!("{path}.meta")),
            format!("(guid: {:?})", &reference[7..]),
        )
        .unwrap();
    }
    let write = |id| {
        save_prefab(
            &root.join(top),
            &PrefabDefinition::Variant {
                base: base.into(),
                structure: vec![PrefabOp::Mount {
                    nested: NestedPrefab {
                        guid: base.into(),
                        parent: EntityId::from_raw(20),
                        members: vec![(EntityId::from_raw(20), EntityId::from_raw(id))],
                    },
                }],
                overrides: vec![],
            },
        )
        .unwrap()
    };
    write(21);
    check(root, 0);
    let output = Temp::new("nested-output");
    for command in ["cook", "pack"] {
        let dest = output.0.join(command);
        let run = || {
            super::xgc()
                .arg(command)
                .args([root, &dest])
                .output()
                .unwrap()
        };
        let result = run();
        assert!(result.status.success(), "{result:?}");
        assert_eq!(
            fs::read(dest.join(bottom)).unwrap(),
            fs::read(root.join(bottom)).unwrap()
        );
        let original = snapshot(&dest);
        write(1000);
        let report = String::from_utf8(check(root, 2).stdout).unwrap();
        assert!(report.contains("project.id_watermark"), "{report}");
        let result = run();
        assert!(
            !result.status.success()
                && String::from_utf8_lossy(&result.stderr).contains("next_entity_id"),
            "{result:?}"
        );
        assert_eq!(snapshot(&dest), original);
        write(21);
    }
    write(0);
    let report = String::from_utf8(check(root, 2).stdout).unwrap();
    assert!(report.contains("project.duplicate_id"), "{report}");
}
