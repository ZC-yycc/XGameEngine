//! 资产烹饪：复制需要的源资产、忽略构建目录、manifest 确定。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use serde_json::{json, Value};
use xgc_asset::{
    cook_project, cook_project_with_runtime, cooked_world_path, pack_project, verify_manifest,
    CookContent, CookManifest, CookRuntime, PackTarget,
};
use xgc_base::scene_catalog::{SceneCatalog, SceneFile};

#[path = "cook/delta.rs"]
mod delta;
#[path = "cook/game.rs"]
mod game;
#[path = "cook/publisher.rs"]
mod publisher;

#[test]
fn cooks_referenced_sources_and_stale_files() {
    let root = std::env::temp_dir().join(format!(
        "xgc_cook_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let out = root.join("cooked");
    std::fs::create_dir_all(root.join("Resources")).unwrap();
    std::fs::create_dir_all(root.join("Scripts")).unwrap();
    std::fs::create_dir_all(root.join("target")).unwrap();
    std::fs::write(root.join("Resources/mesh.glb"), b"glb").unwrap();
    std::fs::write(root.join("Scripts/a.lua"), b"function update() end").unwrap();
    std::fs::write(root.join("input.ron"), b"InputMap()").unwrap();
    std::fs::write(root.join("target/ignored.txt"), b"x").unwrap();
    std::fs::write(root.join("README.md"), b"x").unwrap();

    let manifest = cook_project(&root, &out).unwrap();
    let paths: Vec<_> = manifest
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(
        paths,
        vec!["Resources/mesh.glb", "Scripts/a.lua", "input.ron"]
    );
    assert_eq!(
        std::fs::read(out.join("Resources/mesh.glb")).unwrap(),
        b"glb"
    );
    assert!(!out.join("target/ignored.txt").exists());

    std::fs::write(
        root.join("Scripts/a.lua"),
        b"function update() return 1 end",
    )
    .unwrap();
    std::fs::write(root.join("Scripts/b.lua"), b"return 2").unwrap();
    let manifest = cook_project(&root, &out).unwrap();
    assert_eq!(manifest.files.len(), 4);
    assert_eq!(
        std::fs::read(out.join("Scripts/b.lua")).unwrap(),
        b"return 2"
    );
    let manifest_text = std::fs::read_to_string(out.join("cook.json")).unwrap();
    assert!(manifest_text.contains("Scripts/b.lua"));
    assert_eq!(
        manifest
            .files
            .iter()
            .map(|f| f.path.as_str())
            .collect::<Vec<_>>(),
        vec![
            "Resources/mesh.glb",
            "Scripts/a.lua",
            "Scripts/b.lua",
            "input.ron"
        ]
    );
    std::fs::remove_dir_all(Path::new(&root)).unwrap();
}

#[test]
fn cooks_only_referenced_assets_and_sidecars() {
    let fixture = std::env::temp_dir().join(format!(
        "xgc_prune_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let root = fixture.join("source");
    let out = fixture.join("cooked");
    std::fs::create_dir_all(root.join("models/data")).unwrap();
    std::fs::create_dir_all(root.join("textures")).unwrap();
    std::fs::write(fixture.join("outside.png"), b"outside").unwrap();
    std::fs::write(root.join("a.lua"), b"a").unwrap();
    std::fs::write(root.join("a.lua.meta"), b"meta").unwrap();
    std::fs::write(root.join("b.lua"), b"b").unwrap();
    std::fs::write(
        root.join("models/a.gltf"),
        br#"{
            "asset": {"version": "2.0"},
            "buffers": [{"byteLength": 3, "uri": "data/vertices.bin"}],
            "images": [
                {"uri": "file://../textures/albedo.png"},
                {"uri": "../textures/albedo.png"},
                {"uri": "../../outside.png"},
                {"uri": "../../source/textures/unused.png"},
                {"uri": "data:image/png;base64,AAAA"}
            ]
        }"#,
    )
    .unwrap();
    std::fs::write(root.join("models/data/vertices.bin"), b"bin").unwrap();
    std::fs::write(root.join("models/a.bin"), b"unused").unwrap();
    std::fs::write(root.join("models/b.glb"), b"glb").unwrap();
    std::fs::write(root.join("textures/albedo.png"), b"png").unwrap();
    std::fs::write(root.join("textures/albedo.png.meta"), b"meta").unwrap();
    std::fs::write(root.join("textures/unused.png"), b"unused").unwrap();
    std::fs::write(root.join("input.ron"), b"InputMap()").unwrap();
    let keep = ["a.lua".to_string(), "models/a.gltf".to_string()]
        .into_iter()
        .collect();
    let manifest = xgc_asset::cook_project_filtered(&root, &out, Some(&keep)).unwrap();
    let paths: Vec<_> = manifest
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(
        paths,
        vec![
            "a.lua",
            "a.lua.meta",
            "input.ron",
            "models/a.gltf",
            "models/data/vertices.bin",
            "textures/albedo.png",
            "textures/albedo.png.meta"
        ]
    );
    for unused in [
        "b.lua",
        "models/a.bin",
        "models/b.glb",
        "textures/unused.png",
    ] {
        assert!(!out.join(unused).exists(), "不应烹饪 {unused}");
    }
    std::fs::remove_dir_all(fixture).unwrap();
}

#[test]
fn cooked_signature_covers_the_collision_layers() {
    let fixture = std::env::temp_dir().join(format!("xgc_cook_layers_{}", std::process::id()));
    let root = fixture.join("source");
    let out = fixture.join("cooked");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("a.lua"), b"return 1").unwrap();
    let path = out.join("cook.json");
    let baseline = cook_project(&root, &out).unwrap();
    let baseline_json: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(baseline_json["runtime"].get("layers").is_none());

    let runtime = json!({
        "game_id": null,
        "search_paths": [],
        "input": null,
        "layers": {
            "names": {"3": "Pickup", "31": "Ghost"},
            "masks": {"3": 2147483648u32, "31": 0},
        }
    });
    let manifest = cook_project_with_runtime(
        &root,
        &out,
        serde_json::from_value(runtime.clone()).unwrap(),
        None,
    )
    .unwrap();
    assert_eq!(manifest.files, baseline.files);
    assert_ne!(manifest.signature, baseline.signature);
    assert_eq!(verify_manifest(&out).unwrap().as_ref(), Some(&manifest));
    let mut document: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(document["runtime"]["layers"], runtime["layers"]);

    // 只改掩码且沿用原签名，读回时必须识别出配置变更。
    document["runtime"]["layers"]["masks"]["31"] = json!(1);
    std::fs::write(&path, serde_json::to_vec(&document).unwrap()).unwrap();
    assert_eq!(verify_manifest(&out).unwrap_err(), ["manifest 签名不匹配"]);

    let mut invalid = runtime;
    invalid["layers"]["masks"]["32"] = json!(0);
    let rejected = fixture.join("rejected");
    let message = cook_project_with_runtime(
        &root,
        &rejected,
        serde_json::from_value(invalid).unwrap(),
        None,
    )
    .unwrap_err();
    assert!(
        message.contains("layers") && message.contains("32"),
        "{message}"
    );
    assert!(!rejected.exists());
    std::fs::remove_dir_all(fixture).unwrap();
}

const MARKER: &str = ".xgc-pack-transaction";
const A: &str = "Scenes/Hub.json";
const B: &str = "Scenes/zone/B.json";

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "xgc_catalog_cook_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("source")).unwrap();
        Self(root)
    }

    fn with_scene_scripts() -> Self {
        let fixture = Self::new();
        fs::write(fixture.source().join("a.lua"), b"return 'A'").unwrap();
        fs::write(fixture.source().join("b.lua"), b"return 'B'").unwrap();
        fixture
    }

    fn source(&self) -> PathBuf {
        self.0.join("source")
    }

    fn output(&self) -> PathBuf {
        self.0.join("cooked")
    }

    fn previous(&self) -> PathBuf {
        self.0.join(".xgc-pack-previous-cooked")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn bounded_reader_counts_partial_bytes_and_stops_at_cancel() {
    use xgc_asset::{AssetPaths, ReadAccounting};
    let fixture = Fixture::new();
    let assets = AssetPaths::new(fixture.source(), Default::default(), None);
    let data = vec![42; 100_000];
    let path = fixture.source().join("1.json");
    fs::write(&path, &data).unwrap();
    let mut stats = ReadAccounting::default();
    assert!(assets
        .read_bounded("1.json", 99_999, &mut stats, || Ok(()))
        .is_err());
    assert_eq!(stats.bytes, 0);
    let mut checks = 0;
    let err = assets
        .read_bounded("1.json", 100_000, &mut stats, || {
            checks += 1;
            if checks == 3 {
                return Err("取消".into());
            }
            Ok(())
        })
        .unwrap_err();
    assert_eq!(err, "取消");
    assert_eq!(stats.bytes, 32_768);
    assert_eq!(
        assets
            .read_bounded("1.json", 100_000, &mut stats, || Ok(()))
            .unwrap(),
        data
    );
    assert_eq!(stats.bytes, 132_768);
    assert_eq!(stats.lock_wait_ns, 0);
}

#[test]
fn asset_changes_after_validation_prevent_publish() {
    let fixture = Fixture::with_scene_scripts();
    let old = pack_fixture(&fixture, catalog(), write_world).unwrap();
    let path = fixture.source().join("Cells.xgcells");
    fs::write(&path, b"abc").unwrap();
    let target = PackTarget::prepare(&fixture.source(), &[], &fixture.output()).unwrap();
    let err = pack_project(
        &target,
        CookRuntime::default(),
        CookContent::Playable {
            next_entity_id: 100,
            scene_catalog: catalog(),
            native_plugins: vec![],
        },
        Default::default(),
        |_, _, verified| {
            verified.push(xgc_asset::CookedFile {
                path: "Cells.xgcells".into(),
                size: 3,
                hash: xgc_asset::content_digest(b"abc"),
            });
            fs::write(&path, b"def").unwrap();
            Ok(Default::default())
        },
        |_, _, _| unreachable!(),
        write_world,
    )
    .unwrap_err();
    assert!(err.contains("Cells.xgcells"), "{err}");
    assert_eq!(verify_manifest(&fixture.output()).unwrap(), Some(old));
}

fn catalog() -> SceneCatalog {
    SceneCatalog {
        entry_scene: A.into(),
        build_order: vec![A.into(), B.into()],
        files: [(B, "scenes/deep/crossing.json"), (A, "scenes/landing.json")]
            .into_iter()
            .map(|(scene, world)| SceneFile {
                scene: scene.into(),
                world: cooked_world_path(world).unwrap(),
            })
            .collect(),
    }
}

fn pack_fixture(
    fixture: &Fixture,
    scene_catalog: SceneCatalog,
    write: impl FnMut(&SceneFile, &Path) -> Result<(), String>,
) -> Result<CookManifest, String> {
    let target = PackTarget::prepare(&fixture.source(), &[], &fixture.output())?;
    let (manifest, warning) = pack_project(
        &target,
        CookRuntime::default(),
        CookContent::Playable {
            next_entity_id: 100,
            scene_catalog,
            native_plugins: Vec::new(),
        },
        Default::default(),
        |_, _, _| Ok(["a.lua".into(), "b.lua".into()].into_iter().collect()),
        |_, _, _| unreachable!("没有预制体"),
        write,
    )?;
    assert_eq!(warning, None);
    Ok(manifest)
}

fn write_world(scene: &SceneFile, path: &Path) -> Result<(), String> {
    // 编解码由 CLI 测试覆盖，这里只验证场景登记对应的原始文件字节。
    fs::write(path, scene.scene.as_bytes()).map_err(|err| err.to_string())
}

#[test]
fn package_digest_covers_the_bytes_and_rejects_same_size_edits() {
    let fixture = Fixture::new();
    let source = fixture.source().join("model.glb");
    let out = fixture.output();
    fs::write(&source, b"abc").unwrap();
    let manifest = cook_project(&fixture.source(), &out).unwrap();
    // 固定字节向量独立于写入和复核两端，防止两端同时改错仍能往返。
    assert_eq!(
        manifest.files[0].hash,
        "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
    );
    assert_eq!(manifest.version, 5);
    assert_eq!(manifest.signature.len(), 64);
    assert!(manifest.check_file_bytes("model.glb", b"abd").is_err());
    fs::write(&source, b"abd").unwrap();
    let changed = cook_project(&fixture.source(), &out).unwrap();
    assert_ne!(manifest.signature, changed.signature);
    assert_eq!(
        changed.read_verified_file(&out, "model.glb").unwrap(),
        b"abd"
    );
    assert!(manifest.read_verified_file(&out, "model.glb").is_err());
}

#[test]
fn package_digest_change_rejects_previous_version_without_touching_it() {
    let fixture = Fixture::with_scene_scripts();
    let out = fixture.output();
    let mut manifest = pack_fixture(&fixture, catalog(), write_world).unwrap();
    manifest.version = 4;
    let bytes = serde_json::to_vec_pretty(&manifest).unwrap();
    let path = out.join("cook.json");
    fs::write(&path, &bytes).unwrap();
    let err = verify_manifest(&out).unwrap_err();
    assert!(err[0].contains("cook.json 版本 4 不受支持"), "{err:?}");
    assert!(PackTarget::prepare(&fixture.source(), &[], &out).is_err());
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn game_id_is_required_validated_and_bound_to_package_digest() {
    let fixture = Fixture::with_scene_scripts();
    let out = fixture.output();
    let manifest = pack_fixture(&fixture, catalog(), write_world).unwrap();
    let mut json = serde_json::to_value(manifest).unwrap();
    let file = out.join("cook.json");
    assert!(json["runtime"]
        .as_object_mut()
        .unwrap()
        .remove("game_id")
        .is_some());
    fs::write(&file, serde_json::to_vec(&json).unwrap()).unwrap();
    assert!(verify_manifest(&out).unwrap_err()[0].contains("game_id"));
    json["runtime"]["game_id"] = serde_json::json!("../escape");
    fs::write(&file, serde_json::to_vec(&json).unwrap()).unwrap();
    assert!(verify_manifest(&out).unwrap_err()[0].contains("game_id"));
    json["runtime"]["game_id"] = serde_json::json!("1234567890abcdef1234567890abcdef");
    fs::write(&file, serde_json::to_vec(&json).unwrap()).unwrap();
    assert!(verify_manifest(&out).unwrap_err()[0].contains("签名不匹配"));
}

#[test]
fn playable_catalog_and_worlds_are_signed_and_verified() {
    let fixture = Fixture::with_scene_scripts();
    let catalog = catalog();
    let out = fixture.output();
    let mut calls = Vec::new();
    let first = pack_fixture(&fixture, catalog.clone(), |scene, path| {
        assert!(path.ends_with(&scene.world));
        calls.push(scene.scene.clone());
        write_world(scene, path)
    })
    .unwrap();
    assert_eq!(calls, [B, A]);
    assert_eq!(first.version, 5);
    assert_eq!(
        first.content,
        CookContent::Playable {
            next_entity_id: 100,
            scene_catalog: catalog.clone(),
            native_plugins: Vec::new(),
        }
    );
    assert_eq!(
        first
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        [
            "Worlds/scenes/deep/crossing.xgcb",
            "Worlds/scenes/landing.xgcb",
            "a.lua",
            "b.lua"
        ]
    );
    assert!(!out.join("world.json").exists());
    assert!(!out.join("world.xgcb").exists());
    assert_eq!(verify_manifest(&out).unwrap(), Some(first.clone()));
    let b = &catalog.files[0].world;
    assert_eq!(first.read_verified_file(&out, b).unwrap(), B.as_bytes());
    let manifest_path = out.join("cook.json");
    let first_bytes = fs::read(&manifest_path).unwrap();
    assert_eq!(
        pack_fixture(&fixture, catalog.clone(), write_world).unwrap(),
        first
    );
    assert_eq!(fs::read(&manifest_path).unwrap(), first_bytes);

    let mut bad: Value = serde_json::from_slice(&first_bytes).unwrap();
    bad["content"]["scene_catalog"]["build_order"] = json!([B, A]);
    fs::write(&manifest_path, serde_json::to_vec(&bad).unwrap()).unwrap();
    assert_eq!(verify_manifest(&out).unwrap_err(), ["manifest 签名不匹配"]);
    fs::write(&manifest_path, &first_bytes).unwrap();

    let mut reordered = catalog.clone();
    reordered.build_order.reverse();
    let second = pack_fixture(&fixture, reordered, write_world).unwrap();
    assert_eq!(second.files, first.files);
    assert_ne!(second.signature, first.signature);

    let extra = out.join("Worlds/extra.xgcb");
    fs::write(&extra, b"not registered").unwrap();
    assert!(verify_manifest(&out).unwrap_err()[0].contains("extra.xgcb"));
    assert!(PackTarget::prepare(&fixture.source(), &[], &out).is_err());
    assert_eq!(fs::read(&extra).unwrap(), b"not registered");
    fs::remove_file(extra).unwrap();
    fs::write(out.join(b), b"corrupt").unwrap();
    assert_eq!(
        second.read_verified_file(&out, b).unwrap_err(),
        format!("文件内容变化：{b}")
    );
    fs::remove_file(out.join(b)).unwrap();
    assert_eq!(
        verify_manifest(&out).unwrap_err(),
        [format!("缺少文件：{b}")]
    );
}

#[test]
fn invalid_or_incomplete_world_sets_never_replace_the_package() {
    let fixture = Fixture::with_scene_scripts();
    let out = fixture.output();
    let known = pack_fixture(&fixture, catalog(), write_world).unwrap();
    let mut invalid = catalog();
    invalid.files[0].world = "world.xgcb".into();
    let error = pack_fixture(&fixture, invalid, write_world).unwrap_err();
    assert!(error.contains("必须登记到 Worlds/ 下的 .xgcb"), "{error}");
    let mut collision = catalog();
    collision.files[0].world = "Worlds/scenes/map.xgcb".into();
    collision.files[1].world = "Worlds/scenes/map.xgcb/a.xgcb".into();
    let error = pack_fixture(&fixture, collision, write_world).unwrap_err();
    assert!(error.contains("路径同时是文件和目录"), "{error}");
    let mut catalog = catalog();
    catalog.files.reverse();
    let mut written = Vec::new();
    let error = pack_fixture(&fixture, catalog, |scene, path| {
        written.push(scene.scene.clone());
        if scene.scene == B {
            return Err("B 写入后自检失败".into());
        }
        write_world(scene, path)
    })
    .unwrap_err();
    assert_eq!(written, [A, B]);
    assert_eq!(error, "B 写入后自检失败");
    assert_eq!(verify_manifest(&out).unwrap(), Some(known));
    assert!(!fixture.previous().exists());
}

#[test]
fn both_reserved_names_are_checked_before_recovery() {
    let fixture = Fixture::new();
    let source = fixture.source();
    let out = fixture.output();
    let previous = fixture.previous();
    let old = br#"{"version":2,"files":[],"signature":"archive"}"#;
    fs::create_dir_all(out.join(MARKER)).unwrap();
    fs::write(out.join("cook.json"), old).unwrap();
    let error = PackTarget::prepare(&source, &[], &out).err().unwrap();
    assert!(error.contains("cook.json 版本 2 不受支持"), "{error}");
    assert!(out.join(MARKER).is_dir());
    assert_eq!(fs::read(out.join("cook.json")).unwrap(), old);
    assert!(!previous.exists());

    fs::rename(&out, &previous).unwrap();
    let error = PackTarget::prepare(&source, &[], &out).err().unwrap();
    assert!(error.contains("cook.json 版本 2 不受支持"), "{error}");
    assert!(!out.exists());
    assert!(previous.join(MARKER).is_dir());
    assert_eq!(fs::read(previous.join("cook.json")).unwrap(), old);

    let alternate = fixture.0.join("alternate");
    let target = PackTarget::prepare(&source, &[], &alternate).unwrap();
    let (new, _) = pack_project(
        &target,
        CookRuntime::default(),
        CookContent::Playable {
            next_entity_id: 100,
            scene_catalog: catalog(),
            native_plugins: Vec::new(),
        },
        Default::default(),
        |_, _, _| Ok(Default::default()),
        |_, _, _| unreachable!("没有预制体"),
        write_world,
    )
    .unwrap();
    fs::rename(alternate, &out).unwrap();
    let error = PackTarget::prepare(&source, &[], &out).err().unwrap();
    assert!(error.contains("cook.json 版本 2 不受支持"), "{error}");
    assert_eq!(verify_manifest(&out).unwrap(), Some(new));
    assert!(previous.join(MARKER).is_dir());
    assert_eq!(fs::read(previous.join("cook.json")).unwrap(), old);
}

#[test]
fn recovers_only_a_valid_owned_previous_and_protects_every_input() {
    let fixture = Fixture::with_scene_scripts();
    let source = fixture.source();
    let out = fixture.output();
    let previous = fixture.previous();
    let missing = source.join("missing.json");
    let protected = previous.join("other-world.json");
    let error = PackTarget::prepare(&source, &[&missing, &protected], &out)
        .err()
        .unwrap();
    assert!(error.contains("发布路径覆盖源项目或世界"), "{error}");
    assert!(!previous.exists());
    let old = pack_fixture(&fixture, catalog(), write_world).unwrap();
    fs::create_dir(out.join(MARKER)).unwrap();
    fs::rename(&out, &previous).unwrap();
    PackTarget::prepare(&source, &[&missing], &out).unwrap();
    assert_eq!(verify_manifest(&out).unwrap(), Some(old));
    assert!(!out.join(MARKER).exists());
    assert!(!previous.exists());

    fs::create_dir_all(previous.join(MARKER)).unwrap();
    PackTarget::prepare(&source, &[], &out).unwrap();
    assert!(!previous.exists());
    assert!(out.join("cook.json").is_file());
}

#[test]
fn asset_packages_reuse_no_change_and_rebuild_after_source_removal() {
    let fixture = Fixture::new();
    let source = fixture.source();
    let out = fixture.output();
    fs::create_dir(source.join("nested")).unwrap();
    fs::write(source.join("nested/remove.lua"), b"return 1").unwrap();
    fs::write(source.join("keep.lua"), b"return 2").unwrap();
    let first = cook_project(&source, &out).unwrap();
    assert_eq!(first.content, CookContent::Assets {});
    let manifest_path = out.join("cook.json");
    let asset_path = out.join("keep.lua");
    let stamp = SystemTime::UNIX_EPOCH + Duration::from_secs(1_640_000_000);
    for path in [&asset_path, &manifest_path] {
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
    }
    assert_eq!(cook_project(&source, &out).unwrap(), first);
    for path in [&asset_path, &manifest_path] {
        assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), stamp);
    }
    assert!(PackTarget::prepare(&source, &[], &out).is_err());
    fs::create_dir(out.join("unknown-empty")).unwrap();
    assert!(cook_project(&source, &out).is_err());
    assert!(out.join("unknown-empty").is_dir());
    fs::remove_dir(out.join("unknown-empty")).unwrap();

    fs::remove_file(source.join("nested/remove.lua")).unwrap();
    let second = cook_project(&source, &out).unwrap();
    assert_eq!(second.files.len(), 1);
    assert!(!out.join("nested").exists());
    assert!(!fixture.previous().exists());
    assert_eq!(verify_manifest(&out).unwrap(), Some(second));

    let mut value: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    value["content"]["scene_catalog"] = json!({});
    fs::write(&manifest_path, serde_json::to_vec(&value).unwrap()).unwrap();
    let errors = verify_manifest(&out).unwrap_err();
    assert!(
        errors[0].contains("解析失败") && errors[0].contains("scene_catalog"),
        "{errors:?}"
    );
}

#[test]
fn startup_consumes_the_verified_bytes_and_switches_recheck_disk() {
    let fixture = Fixture::with_scene_scripts();
    let out = fixture.output();
    let scenes = catalog();
    pack_fixture(&fixture, scenes.clone(), write_world).unwrap();
    let path = &scenes.files[0].world;
    let start = || {
        xgc_asset::verify_manifest_with_file(&out, None, |manifest| {
            let CookContent::Playable { scene_catalog, .. } = &manifest.content else {
                panic!()
            };
            Some(&scene_catalog.select(Some("crossing")).unwrap().0.world)
        })
    };
    let package = start().unwrap().unwrap();
    // 验包后被替换的启动文件不能流入本次启动，下次切关仍须看到文件已变。
    fs::write(out.join(path), b"changed").unwrap();
    assert_eq!(package.selected_bytes.unwrap(), B.as_bytes());
    assert!(package.manifest.read_verified_file(&out, path).is_err());
    fs::write(out.join(path), B).unwrap();
    fs::write(out.join(&scenes.files[1].world), b"changed").unwrap();
    assert!(start().is_err(), "未选中的世界损坏也必须拒绝启动");
}
