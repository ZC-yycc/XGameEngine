//! 仅在临时工程副本改变源文件。
use super::{
    library::{export, Batch, Counts, Item},
    Panel,
};
use crate::scratch::Scratch;
use std::{
    fs,
    path::{Path, PathBuf},
};
use xgc_render::{decode_glb, load_model};

const FOX: &str = "Resources/Fox.gltf";
const MAT: &str = "Resources/Materials/Wood.mat";
const BIN: &str = "Resources/Fox.bin";
const PNG: &str = "Resources/Texture.png";

fn project() -> (Scratch, PathBuf, Panel) {
    let dir = Scratch::new();
    let root = dir.0.join("sample");
    fs::create_dir_all(root.join("Resources/Materials")).unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    for path in [FOX, MAT, PNG, BIN] {
        fs::copy(sample.join(path), root.join(path)).unwrap();
    }
    let mut panel = Panel::default();
    for path in [FOX, MAT] {
        panel.items.insert(path.into(), Item::default());
    }
    (dir, root, panel)
}

fn run(panel: &mut Panel, root: &Path) -> Counts {
    let jobs = panel
        .items
        .iter()
        .map(|(p, item)| item.request(p))
        .collect();
    let result = Batch::run(root, jobs).apply(&mut panel.items);
    eprintln!(
        "import built={} reused={} failed={} time={:?} error={:?}",
        result.built, result.reused, result.failed, result.elapsed, panel.items[FOX].error
    );
    result
}

fn replace_position(root: &Path) {
    let gltf: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join(FOX)).unwrap()).unwrap();
    let id = gltf["meshes"][0]["primitives"][0]["attributes"]["POSITION"]
        .as_u64()
        .unwrap() as usize;
    let pos = &gltf["accessors"][id];
    let view = &gltf["bufferViews"][pos["bufferView"].as_u64().unwrap() as usize];
    let index = (pos["byteOffset"].as_u64().unwrap_or(0) + view["byteOffset"].as_u64().unwrap_or(0))
        as usize;
    let mut bytes = fs::read(root.join(BIN)).unwrap();
    let old = f32::from_le_bytes(bytes[index..index + 4].try_into().unwrap());
    bytes[index..index + 4].copy_from_slice(&(old + 1.0).to_le_bytes());
    fs::write(root.join(BIN), bytes).unwrap();
}

#[test]
fn asset_import_only_rebuilds_changed_inputs_and_exports_a_standalone_mesh() {
    let (dir, root, mut panel) = project();
    assert_eq!(run(&mut panel, &root).built, 2);
    let fox = panel.items[FOX].good.as_ref().unwrap();
    assert_eq!(fox.key.files.len(), 3);
    let original = load_model(&root.join(FOX)).unwrap();
    assert!(original.texture.is_some() && original.skin.is_some());
    assert_eq!(original.animations.as_ref().unwrap().clips.len(), 3);
    assert!(decode_glb(&fox.bytes).unwrap() == original);
    let mat = panel.items[MAT].good.as_ref().unwrap().bytes.as_ptr();
    let cached = fox.bytes.as_ptr();
    let reuse = run(&mut panel, &root);
    assert_eq!((reuse.built, reuse.reused, reuse.failed), (0, 2, 0));
    assert_eq!(
        cached,
        panel.items[FOX].good.as_ref().unwrap().bytes.as_ptr()
    );
    replace_position(&root);
    let output = dir.0.join("model.glb");
    assert!(export(&root, FOX, &panel.items[FOX], &output).is_err());
    assert!(!output.exists());
    let changed = run(&mut panel, &root);
    assert_eq!((changed.built, changed.reused, changed.failed), (1, 1, 0));
    assert_eq!(mat, panel.items[MAT].good.as_ref().unwrap().bytes.as_ptr());
    let edited = load_model(&root.join(FOX)).unwrap();
    assert_ne!(edited.positions[0], original.positions[0]);
    export(&root, FOX, &panel.items[FOX], &output).unwrap();
    assert!(load_model(&output).unwrap() == edited);
    assert!(export(&root, FOX, &panel.items[FOX], &root.join("new.glb")).is_err());
    assert!(export(&root, FOX, &panel.items[FOX], &dir.0.join("wrong.mat")).is_err());
    panel.items.get_mut(FOX).unwrap().skip_clips = true;
    assert!(panel.items[FOX].pending());
    let result = run(&mut panel, &root);
    assert_eq!((result.built, result.reused), (1, 1));
    let bytes = &panel.items[FOX].good.as_ref().unwrap().bytes;
    let mesh = decode_glb(bytes).unwrap();
    assert!(mesh.animations.is_none() && mesh.texture == edited.texture);
    assert!(export(&root, FOX, &panel.items[FOX], &output).is_err());
    assert!(load_model(&output).unwrap() == edited);
    let digest = xgc_asset::content_digest(bytes);
    panel.clear();
    assert!(panel.items[FOX].good.is_none());
    assert_eq!(run(&mut panel, &root).built, 2);
    assert_eq!(
        digest,
        xgc_asset::content_digest(&panel.items[FOX].good.as_ref().unwrap().bytes)
    );
}

#[test]
fn asset_import_preserves_last_preview_and_recovers_from_removed_or_corrupt_files() {
    let (dir, root, mut panel) = project();
    assert_eq!(run(&mut panel, &root).built, 2);
    let old = panel.items[FOX].good.as_ref().unwrap().bytes.clone();
    for path in [BIN, PNG] {
        let file = root.join(path);
        let content = fs::read(&file).unwrap();
        if path == BIN {
            fs::remove_file(&file).unwrap();
        } else {
            fs::write(&file, &content[..12]).unwrap();
        }
        let bad = run(&mut panel, &root);
        assert_eq!((bad.failed, bad.reused), (1, 1));
        let item = &panel.items[FOX];
        assert!(item
            .error
            .as_ref()
            .unwrap()
            .contains(Path::new(path).file_name().unwrap().to_str().unwrap()));
        assert!(item.good.as_ref().unwrap().bytes == old);
        assert!(export(&root, FOX, item, &dir.0.join("stale.glb")).is_err());
        fs::write(&file, content).unwrap();
        assert_eq!(run(&mut panel, &root).reused, 2);
        assert!(panel.items[FOX].error.is_none());
    }
    let text = fs::read_to_string(root.join(FOX)).unwrap();
    fs::write(root.join(FOX), text.replace("Fox.bin", "../../Fox.bin")).unwrap();
    assert_eq!(run(&mut panel, &root).failed, 1);
    assert!(panel.items[FOX]
        .error
        .as_ref()
        .unwrap()
        .contains("external path"));
}
