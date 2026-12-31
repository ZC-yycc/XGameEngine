//! 增量输入来自另一台构建机。失败必须保留可运行版本，成功后两份包互不影响。

use std::fs;
use std::path::Path;

use serde_json::{json, Value};
use xgc_asset::{
    apply_delta, cook_project, cook_project_with_prefab_dependencies, pack_project,
    verify_manifest, CookContent, CookManifest, CookRuntime, PackTarget,
};

use super::{catalog, pack_fixture, write_world, Fixture, MARKER};

fn asset_delta(f: &Fixture, dest: &Path) -> Result<CookManifest, String> {
    cook_project_with_prefab_dependencies(
        &f.source(),
        dest,
        Some(&f.output().join("cook.json")),
        CookRuntime::default(),
        |_, _| unreachable!("无项目着色器"),
        |_, _, _| unreachable!("无预制体"),
    )
}

#[test]
fn rejects_extra_missing_or_malformed_inputs_without_changing_the_live_package() {
    let f = Fixture::with_scene_scripts();
    let base = f.output();
    let frozen = cook_project(&f.source(), &base).unwrap();
    fs::write(f.source().join("b.lua"), b"return 'C'").unwrap();
    let delta = f.0.join("delta");
    let goal = asset_delta(&f, &delta).unwrap();
    let header = delta.join("delta.json");
    let bytes = fs::read(&header).unwrap();
    let original: Value = serde_json::from_slice(&bytes).unwrap();
    let reject = || {
        assert!(apply_delta(&base, &delta, &base, None).is_err());
        assert_eq!(verify_manifest(&base).unwrap().as_ref(), Some(&frozen));
        assert!(!f.previous().exists());
    };
    for (key, bad) in [
        ("version", json!(2)),
        ("base", json!(goal.signature)),
        ("extra", json!(true)),
    ] {
        let mut doc = original.clone();
        doc[key] = bad;
        fs::write(&header, serde_json::to_vec(&doc).unwrap()).unwrap();
        reject();
    }
    let mut bad = original;
    bad["target"]["runtime"]["search_paths"] = json!(["changed"]);
    fs::write(&header, serde_json::to_vec(&bad).unwrap()).unwrap();
    reject();
    fs::write(&header, bytes).unwrap();
    let extra = delta.join("extra.lua");
    fs::write(&extra, b"not registered").unwrap();
    reject();
    fs::remove_file(extra).unwrap();
    let payload = delta.join("blobs").join(&goal.files[1].hash);
    fs::remove_file(&payload).unwrap();
    reject();
    fs::write(&payload, b"return 'D'").unwrap();
    reject();
    fs::write(payload, b"return 'C'").unwrap();
    assert_eq!(apply_delta(&base, &delta, &base, None).unwrap().0, goal);
    assert!(apply_delta(&base, &delta, &base, None).is_err());
    assert_eq!(verify_manifest(&base).unwrap(), Some(goal));
}

#[test]
fn unchanged_files_stay_independent_and_an_empty_target_removes_all_files() {
    let f = Fixture::with_scene_scripts();
    let base = f.output();
    let original = cook_project(&f.source(), &base).unwrap();
    let same = f.0.join("same");
    assert_eq!(asset_delta(&f, &same).unwrap(), original);
    assert!(!same.join("blobs").exists());
    let clone = f.0.join("independent");
    apply_delta(&base, &same, &clone, None).unwrap();
    fs::write(clone.join("a.lua"), b"local edit").unwrap();
    assert_eq!(verify_manifest(&base).unwrap(), Some(original));
    for path in ["a.lua", "b.lua"] {
        fs::remove_file(f.source().join(path)).unwrap();
    }
    let empty = f.0.join("empty");
    let expected = asset_delta(&f, &empty).unwrap();
    assert!(expected.files.is_empty());
    assert!(!empty.join("blobs").exists());
    // 基包中将被删除的文件也必须完整，不能用增量掩盖上次发布的损坏。
    fs::write(base.join("a.lua"), b"return 'X'").unwrap();
    assert!(apply_delta(&base, &empty, &base, None).is_err());
    fs::write(base.join("a.lua"), b"return 'A'").unwrap();
    fs::create_dir(base.join(MARKER)).unwrap();
    fs::rename(&base, f.previous()).unwrap();
    assert_eq!(apply_delta(&base, &empty, &base, None).unwrap().0, expected);
    assert_eq!(fs::read_dir(base).unwrap().count(), 1);
    assert!(!f.previous().exists());
}

#[test]
fn changed_world_is_transmitted_once_and_a_failed_encoder_leaves_no_delta() {
    let f = Fixture::with_scene_scripts();
    let base = f.output();
    let old = pack_fixture(&f, catalog(), write_world).unwrap();
    let delta = f.0.join("delta");
    let target =
        PackTarget::prepare_delta(&f.source(), &[], &delta, &base.join("cook.json")).unwrap();
    let pack = |fail| {
        pack_project(
            &target,
            CookRuntime::default(),
            old.content.clone(),
            Default::default(),
            |_, _, _| Ok(["a.lua".into(), "b.lua".into()].into_iter().collect()),
            |_, _, _| unreachable!("无预制体"),
            |scene, path| {
                if scene.scene == super::B {
                    fs::write(path, b"new world").unwrap();
                    return Ok(());
                }
                if fail {
                    return Err("世界回读失败".into());
                }
                write_world(scene, path)
            },
        )
    };
    assert_eq!(pack(true).unwrap_err(), "世界回读失败");
    assert!(!delta.exists());
    let goal = pack(false).unwrap().0;
    assert_eq!(fs::read_dir(delta.join("blobs")).unwrap().count(), 1);
    assert!(matches!(goal.content, CookContent::Playable { .. }));
    assert_eq!(apply_delta(&base, &delta, &base, None).unwrap().0, goal);
    assert_eq!(
        fs::read(base.join(&catalog().files[0].world)).unwrap(),
        b"new world"
    );
}

#[test]
fn rejects_output_overlap_and_foreign_base_kinds() {
    let f = Fixture::with_scene_scripts();
    let base = f.output();
    let frozen = cook_project(&f.source(), &base).unwrap();
    let delta = f.0.join("delta");
    assert!(PackTarget::prepare_delta(&f.source(), &[], &delta, &base.join("cook.json")).is_err());
    assert!(asset_delta(&f, &base.join("transfer")).is_err());
    assert!(asset_delta(&f, &f.source().join("transfer")).is_err());
    asset_delta(&f, &delta).unwrap();
    for bad in [
        base.join("nested"),
        delta.clone(),
        delta.join("nested"),
        f.0.clone(),
    ] {
        assert!(apply_delta(&base, &delta, &bad, None).is_err());
    }
    assert!(!delta.join("nested").exists());
    assert_eq!(verify_manifest(&base).unwrap(), Some(frozen));
}
