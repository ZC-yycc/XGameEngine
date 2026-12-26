//! MeshCache 回归：builtin、缺失、GUID 拒绝、真实 GLB 缓存。

use std::path::Path;

use xgc_asset::{scan, AssetPaths, SearchPaths};
use xgc_render::MeshCache;

#[test]
fn builtin_missing_and_guid_are_distinguished() {
    let mut cache = MeshCache::new(".");
    assert!(cache.get("builtin://quad").unwrap().is_some());
    assert!(cache.get("missing.glb").unwrap().is_none());
    assert!(cache.get("guid://abc").is_err());
    assert!(cache.get("../escape.glb").is_err());
    assert_eq!(cache.len(), 1);
}

#[test]
fn loads_and_caches_box_glb_when_available() {
    let root = Path::new("../../../projects/XGame/Resources");
    if !root.join("Box.glb").exists() {
        eprintln!("skip: 没有 Box.glb");
        return;
    }
    let mut cache = MeshCache::new(root);
    let mesh = cache.get("Box.glb").unwrap().unwrap();
    assert_eq!(mesh.positions.len(), 24);
    assert_eq!(mesh.indices.len(), 36);
    let cached = cache.get("Box.glb").unwrap().unwrap();
    assert_eq!(cached.positions.len(), 24);
    assert_eq!(cache.len(), 1);
}

#[test]
fn loads_model_from_the_first_matching_search_root() {
    let dir = std::env::temp_dir().join(format!("xgc-model-search-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("First")).unwrap();
    std::fs::create_dir_all(dir.join("Second")).unwrap();
    std::fs::copy(
        "../../../projects/XGame/Resources/Box.glb",
        dir.join("First/Box.glb"),
    )
    .unwrap();
    std::fs::write(dir.join("Second/Box.glb"), "invalid model").unwrap();
    let paths = AssetPaths::new(
        &dir,
        SearchPaths::new(&["First".into(), "Second".into()]),
        None,
    );
    let mut cache = MeshCache::with_assets(paths.clone());
    let mesh = cache.get("Box.glb").unwrap().unwrap();
    assert_eq!((mesh.positions.len(), mesh.indices.len()), (24, 36));
    // 直接命中的文件格式有错也应报错，不能静默换成 fallback 的不同模型。
    std::fs::write(dir.join("Box.glb"), "invalid direct model").unwrap();
    let mut cache = MeshCache::with_assets(paths);
    assert!(cache.get("Box.glb").is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn resolves_guid_through_asset_catalog() {
    let root = Path::new("../../../projects/XGame");
    if !root.exists() {
        eprintln!("skip: 没有 projects/XGame");
        return;
    }
    let catalog = scan(root).unwrap();
    let mut cache = MeshCache::with_catalog(".", catalog);
    let mesh = cache
        .get("guid://43b41a2008432f77ca7fbca93854f890")
        .unwrap()
        .unwrap();
    assert_eq!(mesh.positions.len(), 24);
    assert_eq!(mesh.indices.len(), 36);
}

#[test]
fn batch_commits_in_entity_order_even_when_resident_models_are_evicted() {
    use xgc_world::{GlobalTransform, MeshRenderer, World};

    let dir = std::env::temp_dir().join(format!("xgc-import-order-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::create_dir(dir.join("Models")).unwrap();
    let files = ["z.glb", "a.glb", "b.glb", "c.glb", "d.glb", "e.glb"];
    for path in files {
        std::fs::copy(
            "../../../projects/XGame/Resources/Box.glb",
            dir.join("Models").join(path),
        )
        .unwrap();
    }
    let mut cache = MeshCache::with_assets(AssetPaths::new(
        &dir,
        SearchPaths::new(&["Models".into()]),
        None,
    ));
    let world = |names: &[&str]| {
        let mut world = World::new();
        for &model in names {
            world.spawn((
                GlobalTransform::default(),
                MeshRenderer {
                    model: model.into(),
                },
            ));
        }
        world
    };
    cache.set_budget_bytes(1);
    assert!(cache.get("b.glb").unwrap().is_some());
    // b 在计划阶段已驻留，轮到它时已被驱逐。重复的静态 z 只应参与一次导入。
    let all = world(&[
        "z.glb",
        "missing.glb",
        "a.glb",
        "z.glb",
        "b.glb",
        "c.glb",
        "d.glb",
        "e.glb",
    ]);
    assert!(xgc_render::scene_bounds(&all, &mut cache)
        .unwrap()
        .is_some());
    assert_eq!(
        cache.drain_evicted(),
        ["b.glb", "z.glb", "a.glb", "b.glb", "c.glb", "d.glb"]
    );
    assert_eq!(cache.len(), 1);

    // 后面的非法路径可先失败，但交给用户的应是更早的坏文件，之后的结果一律丢弃。
    std::fs::write(dir.join("bad.glb"), b"bad").unwrap();
    let bad = world(&[
        "a.glb",
        "bad.glb",
        "../escape.glb",
        "c.glb",
        "d.glb",
        "z.glb",
        "b.glb",
    ]);
    let err = xgc_render::scene_bounds(&bad, &mut cache).unwrap_err();
    assert!(matches!(err, xgc_render::MeshError::Glb(_)));
    assert_eq!(cache.drain_evicted(), ["e.glb"]);
    assert_eq!(cache.len(), 1);
    assert!(xgc_render::scene_bounds(&all, &mut cache)
        .unwrap()
        .is_some());
    std::fs::remove_dir_all(dir).unwrap();
}
