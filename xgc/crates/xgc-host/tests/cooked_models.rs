//! 先按正式路径验包，再在模型懒读前替换内容。只在打开游戏包时体检查不到这种变化。

use std::fs;
use std::path::Path;
use std::time::Instant;

use xgc_asset::{CookContent, CookRuntime, PackTarget};
use xgc_host::CookedSession;
use xgc_render::MeshCache;
use xgc_world::World;

#[path = "../../../tests/support/scratch.rs"]
mod scratch;
#[path = "../../xgc-render/tests/support/textured_glb.rs"]
mod textured_glb;

const MODEL: &str = "Resources/zone-000.glb";
const SECOND: &str = "Resources/zone-001.glb";
const GUID: &str = "11111111111111111111111111111111";

fn package(root: &Path, edge: usize) -> (CookedSession, String) {
    let resources = root.join("Resources");
    fs::create_dir_all(resources.join("Meshes")).unwrap();
    textured_glb::write_models(&resources, 2, edge);
    assert!(textured_glb::verify_models(&resources, 2, edge) > 0);
    fs::write(
        root.join(format!("{MODEL}.meta")),
        format!(r#"(guid:"{GUID}")"#),
    )
    .unwrap();
    // 使用实际 S5 贴图，两个 PNG 格式和长度相同，像素不同。
    for (path, image) in [(MODEL, "a.png"), (SECOND, "b.png")] {
        let bytes = fs::read(root.join(path)).unwrap();
        let start = bytes.windows(4).position(|w| w == b"\x89PNG").unwrap();
        let end = bytes.windows(4).rposition(|w| w == b"IEND").unwrap() + 8;
        fs::write(resources.join(image), &bytes[start..end]).unwrap();
    }
    fs::write(resources.join("points.bin"), [0; 36]).unwrap();
    fs::write(
        resources.join("Meshes/tri.gltf"),
        r#"{
        "buffers":[{"uri":"file://../points.bin","byteLength":36}],
        "bufferViews":[{"buffer":0,"byteLength":36}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],
        "materials":[{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}],
        "textures":[{"source":0}],"images":[{"uri":"../a.png"}]
    }"#,
    )
    .unwrap();
    pack(root, &[MODEL, SECOND, "Resources/Meshes/tri.gltf"])
}

fn pack(root: &Path, models: &[&str]) -> (CookedSession, String) {
    let out = root.join("game");
    let target = PackTarget::prepare(root, &[], &out).unwrap();
    let mut catalog = xgc_store::SceneCatalog::from_world_paths("main.json", ["main.json"]);
    catalog.files[0].world = xgc_asset::cooked_world_path("main.json").unwrap();
    let mut world = World::new();
    world.spawn((xgc_world::Transform::default(),));
    let world = world.world_data();
    xgc_asset::pack_project(
        &target,
        CookRuntime {
            search_paths: vec!["Resources".into()],
            ..Default::default()
        },
        CookContent::Playable {
            next_entity_id: world.next_id,
            scene_catalog: catalog,
            native_plugins: Vec::new(),
        },
        Default::default(),
        |_, _, _| Ok(models.iter().copied().map(String::from).collect()),
        |_, _, _| panic!("夹具不含预制体"),
        |_, path| xgc_store::save_world_binary(path, &world).map_err(|err| err.to_string()),
    )
    .unwrap();
    CookedSession::open(&out, None, None).unwrap()
}

fn cache(session: &CookedSession, scene: &str) -> MeshCache {
    session
        .runner(
            session.restore_world().unwrap(),
            scene.to_owned(),
            Default::default(),
            false,
            xgc_store::DataScope::Automation,
        )
        .unwrap()
        .1
}

fn expect_change(cache: &mut MeshCache, model: &str, path: &str) {
    let Err(err) = cache.get(model) else {
        panic!("未拒绝被替换的 {path}")
    };
    assert!(
        err.to_string().contains(&format!("文件内容变化：{path}")),
        "{err}"
    );
    assert!(cache.is_empty());
}

#[test]
fn eviction_rechecks_bytes_before_decode_even_when_replacement_is_valid() {
    let root = scratch::Scratch::new();
    let (session, scene) = package(&root.0, 8);
    let mut meshes = cache(&session, &scene);
    let file = session.root().join(MODEL);
    assert!(meshes
        .get("zone-000.glb")
        .unwrap()
        .unwrap()
        .texture
        .is_some());
    fs::copy(session.root().join(SECOND), file).unwrap();
    meshes.set_budget_bytes(0);
    assert!(meshes.is_empty());
    expect_change(&mut meshes, "zone-000.glb", MODEL);
    expect_change(&mut meshes, &format!("guid://{GUID}"), MODEL);
}

#[test]
fn cooked_gltf_checks_document_buffer_and_image_at_their_own_paths() {
    let root = scratch::Scratch::new();
    let (session, scene) = package(&root.0, 8);
    let name = "Meshes/tri.gltf";
    let mut meshes = cache(&session, &scene);
    assert!(meshes.get(name).unwrap().unwrap().texture.is_some());
    for path in [
        "Resources/points.bin",
        "Resources/a.png",
        "Resources/Meshes/tri.gltf",
    ] {
        let file = session.root().join(path);
        let original = fs::read(&file).unwrap();
        let mut changed = original.clone();
        if path.ends_with(".png") {
            changed = fs::read(root.0.join("Resources/b.png")).unwrap();
        } else {
            changed[0] ^= 1;
        }
        assert_eq!(changed.len(), original.len());
        fs::write(&file, changed).unwrap();
        expect_change(&mut cache(&session, &scene), name, path);
        fs::write(&file, original).unwrap();
    }
}

/// 用验收机的两次失败原文验证失败边界，避免只对人造的短文件有效。
#[test]
fn cooked_s5_failures_are_identified_before_png_decode() {
    use std::io::Read;

    for case in ["first-059", "revisit-062"] {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../acceptance/s5/first-traversal/diagnostics")
            .join(case);
        let expand = |name: &str| {
            let mut bytes = Vec::new();
            flate2::read::GzDecoder::new(fs::File::open(dir.join(name)).unwrap())
                .read_to_end(&mut bytes)
                .unwrap();
            bytes
        };
        let root = scratch::Scratch::new();
        fs::create_dir(root.0.join("Resources")).unwrap();
        fs::write(root.0.join(MODEL), expand("unbuffered.glb.gz")).unwrap();
        let (session, scene) = pack(&root.0, &[MODEL]);
        let mut meshes = cache(&session, &scene);
        assert!(meshes.get(MODEL).unwrap().unwrap().texture.is_some());
        meshes.set_budget_bytes(0);
        let file = session.root().join(MODEL);
        fs::write(&file, expand("post-failure.glb.gz")).unwrap();
        let Err(raw) = xgc_render::load_glb(&file) else {
            panic!("{case} 未复现原故障")
        };
        assert!(raw.to_string().contains("CRC error"), "{case} {raw}");
        expect_change(&mut meshes, MODEL, MODEL);
    }
}

#[test]
fn late_files_and_metadata_cannot_redirect_cooked_models() {
    let root = scratch::Scratch::new();
    let (session, scene) = package(&root.0, 8);
    let out = session.root();
    let alias = format!("guid://{GUID}");
    let expected = fs::read(out.join(MODEL)).unwrap();
    fs::copy(out.join(SECOND), out.join("zone-000.glb")).unwrap();
    fs::rename(
        out.join(format!("{MODEL}.meta")),
        out.join(format!("{SECOND}.meta")),
    )
    .unwrap();
    let mut meshes = cache(&session, &scene);
    for model in [&alias[..], "zone-000.glb"] {
        let first = meshes
            .get(model)
            .unwrap()
            .unwrap()
            .texture
            .as_ref()
            .unwrap()
            .rgba[0];
        assert_eq!(first, 50, "验包后的文件替换重定向了 {model}");
    }
    assert_eq!(fs::read(out.join(MODEL)).unwrap(), expected);
    fs::remove_file(out.join(MODEL)).unwrap();
    let mut fresh = cache(&session, &scene);
    let Err(err) = fresh.get("zone-000.glb") else {
        panic!("登记模型丢失应直接报错")
    };
    assert!(err.to_string().contains(MODEL), "{err}");
}

#[test]
#[ignore = "Release 下独占测量 S5 大小的模型从验包、淘汰到重读的实际代价"]
fn cooked_model_read_cost() {
    let root = scratch::Scratch::new();
    let (session, scene) = package(&root.0, 2048);
    let mut meshes = cache(&session, &scene);
    let mut times = Vec::new();
    for i in 0..11 {
        meshes.set_budget_bytes(0);
        assert!(meshes.is_empty());
        let model = if i % 2 == 0 { MODEL } else { SECOND };
        let start = Instant::now();
        let mesh = meshes.get(model).unwrap().unwrap();
        let elapsed = start.elapsed().as_nanos();
        let rgba = &mesh.texture.as_ref().unwrap().rgba;
        assert_eq!(rgba.len(), 16 * 1024 * 1024);
        assert_eq!(rgba[0], if i % 2 == 0 { 50 } else { 102 });
        times.push(elapsed);
    }
    println!("S5 cooked_glb reload_ns={times:?}");
}
