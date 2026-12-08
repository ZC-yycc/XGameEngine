use super::{entity, project, scene, setup, staging_of, write};
use std::fs;
use xgc_migrate::{check_old_project, migrate_old_project, ProjectMigrationError};
use xgc_store::ProjectSession;

#[test]
fn registers_entry_and_unlisted_scenes_without_inserting_them_into_build() {
    let entry = r" .\Outside\a.ron ";
    let build = r" .\Scenes\\b.ron ";
    let root = setup(
        "scene-catalog",
        &project(entry, &[build]),
        &[
            ("Outside/a.ron", &scene(&entity(1))),
            ("Scenes/b.ron", &scene(&entity(2))),
            ("Scenes/Levels/c.ron", &scene(&entity(3))),
            ("Scenes/Levels/p.prefab.ron", "不是场景"),
        ],
    );
    let out = root.with_extension("native");
    let old_check = check_old_project(&root).unwrap();
    assert!(!old_check.has_problems(), "{:?}", old_check.problems);
    assert_eq!(old_check.scenes, 2);
    assert!(old_check
        .hints
        .iter()
        .any(|hint| { hint.contains("[build.unlisted]") && hint.contains("Scenes/Levels/c.ron") }));

    let report = migrate_old_project(&root, &out, false).unwrap();
    assert_eq!(report.scenes, 3);
    let session = ProjectSession::open(&out).unwrap();
    assert_eq!(session.entry_scene(), "scenes/a.json");
    let catalog = &session.manifest().scene_catalog;
    assert_eq!(catalog.entry_scene, entry);
    assert_eq!(catalog.build_order, ["./Scenes//b.ron"]);
    let files: Vec<_> = catalog
        .files
        .iter()
        .map(|file| (file.scene.as_str(), file.world.as_str()))
        .collect();
    assert_eq!(
        files,
        [
            ("Outside/a.ron", "scenes/a.json"),
            ("Scenes/b.ron", "scenes/b.json"),
            ("Scenes/Levels/c.ron", "scenes/Levels/c.json"),
        ]
    );
    let unlisted = session.load_scene("scenes/Levels/c.json").unwrap();
    assert_eq!(unlisted.entities.len(), 1);

    write(&root, "project.ron", &project(entry, &[]));
    let empty_out = root.with_extension("native-empty");
    migrate_old_project(&root, &empty_out, false).unwrap();
    let empty = ProjectSession::open(&empty_out).unwrap();
    assert!(empty.manifest().scene_catalog.build_order.is_empty());
    assert_eq!(empty.manifest().scene_catalog.files.len(), 3);
    fs::remove_dir_all(out).unwrap();
    fs::remove_dir_all(empty_out).unwrap();
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn validates_unlisted_scene_content_only_when_migrating() {
    let root = setup(
        "bad-unlisted-scene",
        &project("Scenes/a.ron", &[]),
        &[
            ("Scenes/a.ron", &scene(&entity(1))),
            ("Scenes/Levels/b.ron", "坏场景"),
        ],
    );
    let out = root.join("native");
    let old_check = check_old_project(&root).unwrap();
    assert!(!old_check.has_problems(), "{:?}", old_check.problems);
    for dry_run in [true, false] {
        let error = migrate_old_project(&root, &out, dry_run).unwrap_err();
        let ProjectMigrationError::Problems(problems) = error else {
            panic!("{error}");
        };
        assert!(problems.iter().any(|problem| {
            problem.contains("[scene.parse]") && problem.contains("Scenes/Levels/b.ron")
        }));
        assert!(!out.exists());
        assert!(!staging_of(&out).exists());
    }
    fs::remove_dir_all(root).unwrap();
}
