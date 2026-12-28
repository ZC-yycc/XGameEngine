//! 项目命令不能绕过登记场景保护，也不能在体检时擅自抬高 ID 水位。

use super::{check, snapshot, xgc, Temp, MAIN_WORLD};
use std::{fs, path::Path};
use xgc_store::{load_world, save_prefab, save_project, save_world, PrefabDefinition};
use xgc_world::{Name, PrefabInstance, World};

#[test]
fn snapshot_commands_cannot_overwrite_a_registered_scene() {
    let temp = Temp::new("snapshots");
    let project = &temp.0;
    let mut settings = super::project_settings(project);
    settings.scene_catalog.files.truncate(1);
    settings.input = None;
    save_project(&project.join("project.xgc"), &settings).unwrap();
    let scene = project.join(MAIN_WORLD);
    save_world(&scene, &World::new().world_data()).unwrap();
    let baseline = fs::read(&scene).unwrap();
    let export = |path: &Path| xgc().arg("export").arg(path).output().unwrap();
    let run = |path: &Path| {
        xgc()
            .arg("run-scripts")
            .arg(&scene)
            .arg(project)
            .arg("1")
            .arg(path)
            .output()
            .unwrap()
    };
    for (output, code) in [(export(&scene), 1), (run(&scene), 2)] {
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("已登记场景"));
    }
    assert_eq!(fs::read(&scene).unwrap(), baseline);
    let detached = project.join("scenes/export.json");
    assert!(export(&detached).status.success());
    assert!(!load_world(&detached).unwrap().entities.is_empty());
    assert!(run(&detached).status.success());
    assert!(load_world(&detached).unwrap().entities.is_empty());
}

#[test]
fn check_reports_entity_ids_and_document_cursors_above_project_watermark() {
    let temp = Temp::new("watermark");
    let root = &temp.0;
    let mut settings = super::project_settings(root);
    settings.scene_catalog.files.truncate(1);
    settings.input = None;
    // 体检必须发现盘上不自洽的水位。写入入口本身禁止降低已有水位。
    settings.next_entity_id = 70;
    save_project(&root.join("project.xgc"), &settings).unwrap();
    let mut main = World::new();
    let external = "Extras/deep.prefab.json";
    main.spawn((PrefabInstance {
        source: external.into(),
        source_id: 70,
        root: true,
    },));
    save_world(&root.join(MAIN_WORLD), &main.world_data()).unwrap();
    let mut nested = World::new();
    nested.reserve_entity_ids(70);
    nested.spawn((Name {
        value: "nested".into(),
    },));
    nested.reserve_entity_ids(20);
    fs::create_dir(root.join("Extras")).unwrap();
    save_prefab(
        &root.join(external),
        &PrefabDefinition::Flat {
            world: nested.world_data(),
        },
    )
    .unwrap();
    let before = snapshot(root);
    let stdout = String::from_utf8(check(root, 2).stdout).unwrap();
    let mut problems = stdout
        .lines()
        .filter(|line| line.contains("[project.id_watermark]"));
    assert_eq!(problems.clone().count(), 2, "{stdout}");
    assert!(problems.all(|line| line.contains("deep.prefab.json")));
    assert!(stdout.contains("文件 ID 水位 91 超出项目 next_entity_id 70"));
    assert!(stdout.contains("实体 ID 70 未低于项目 next_entity_id 70"));
    assert_eq!(snapshot(root), before);
}
