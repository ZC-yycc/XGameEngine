//! 仅在临时工程副本改变源文件。
mod session;
use super::{
    library::{export, Batch, Counts, Item},
    Session,
};
use crate::{fixtures::static_project, scratch::Scratch, EditorState};
use std::{
    fs,
    path::{Path, PathBuf},
};
use xgc_render::{decode_glb, load_model};

const FOX: &str = "Resources/Fox.gltf";
const MAT: &str = "Resources/Materials/Wood.mat";
const BIN: &str = "Resources/Fox.bin";
const PNG: &str = "Resources/Texture.png";

fn copy_sources(root: &Path) {
    fs::create_dir_all(root.join("Resources/Materials")).unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    for path in [FOX, MAT, PNG, BIN] {
        fs::copy(sample.join(path), root.join(path)).unwrap();
    }
}

fn sources() -> (Scratch, EditorState) {
    let dir = static_project();
    copy_sources(&dir.0);
    let state = EditorState::open(&dir.0).unwrap();
    (dir, state)
}

fn project() -> (Scratch, PathBuf, Session) {
    let dir = Scratch::new();
    let root = dir.0.join("sample");
    copy_sources(&root);
    let mut panel = Session::default();
    for path in [FOX, MAT] {
        panel.items.insert(path.into(), Item::default());
    }
    (dir, root, panel)
}

fn run(panel: &mut Session, root: &Path) -> Counts {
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
    panel.clear_cache();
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

#[test]
fn late_import_must_not_recreate_removed_item() {
    let (_dir, root, mut panel) = project();
    let batch = Batch::run(&root, vec![panel.items[MAT].request(MAT)]);
    panel.items.remove(MAT);
    batch.apply(&mut panel.items);
    assert!(!panel.items.contains_key(MAT));
}

#[test]
fn late_import_must_not_fill_new_project_with_identical_paths() {
    let (_dir, root, panel) = project();
    let batch = Batch::run(&root, vec![panel.items[MAT].request(MAT)]);
    let (_dir2, _, mut reopened) = project();
    batch.apply(&mut reopened.items);
    assert!(reopened.items[MAT].good.is_none());
}

#[test]
fn late_import_must_not_replace_changed_options() {
    let (_dir, root, mut panel) = project();
    let batch = Batch::run(&root, vec![panel.items[FOX].request(FOX)]);
    panel.items.get_mut(FOX).unwrap().skip_clips = true;
    batch.apply(&mut panel.items);
    assert!(panel.items[FOX].good.is_none());
}

#[test]
fn late_import_must_not_replace_an_already_committed_batch() {
    let (_dir, root, mut panel) = project();
    let first = Batch::run(&root, vec![panel.items[FOX].request(FOX)]);
    replace_position(&root);
    assert_eq!(run(&mut panel, &root).built, 2);
    let expected = panel.items[FOX].good.as_ref().unwrap().bytes.clone();
    first.apply(&mut panel.items);
    assert!(panel.items[FOX].good.as_ref().unwrap().bytes == expected);
}

#[test]
fn cancel_after_first_output_discards_the_batch_and_skips_later_jobs() {
    let (_dir, root, panel) = project();
    let jobs = [MAT, FOX].map(|name| panel.items[name].request(name));
    let mut progress = Vec::new();
    let batch = Batch::run_until(&root, jobs.into(), |done| {
        progress.push(done);
        done == 0
    });
    assert!(batch.is_none());
    assert_eq!(progress, [0, 1]);
    assert!(panel
        .items
        .values()
        .all(|i| i.good.is_none() && i.error.is_none()));
}

#[test]
fn cancel_after_worker_finishes_drops_unread_result_and_allows_retry() {
    let (_dir, state) = sources();
    let mut panel = Session::default();
    panel.scan(&state).unwrap();
    let mat = panel.view(&state).unwrap().source(MAT).unwrap();
    panel.select(&state, &mat).unwrap();
    let launch = |panel: &mut Session| {
        let (tx, rx) = std::sync::mpsc::channel();
        let target = panel.view(&state).unwrap().selection().unwrap();
        panel
            .start(&state, &target, move || tx.send(()).unwrap())
            .unwrap();
        let all = panel.view(&state).unwrap().all();
        assert!(panel.start(&state, &all, || {}).is_err());
        rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(panel.progress(), Some((1, 1)));
    };
    launch(&mut panel);
    let batch = panel.view(&state).unwrap().all();
    panel.cancel(&state, &batch).unwrap();
    assert!(!panel.poll(&state).unwrap());
    assert!(panel.counts.is_none());
    assert!(panel.items[MAT].good.is_none());
    launch(&mut panel);
    assert!(panel.poll(&state).unwrap());
    assert_eq!(panel.counts.as_ref().unwrap().built, 1);
    assert!(panel.progress().is_none() && panel.items[MAT].good.is_some());
    assert!(panel.items[FOX].good.is_none());
    assert!(!panel.poll(&state).unwrap());

    // 已有产物后再次导入再取消，仍能查看上批统计并清缓存。
    launch(&mut panel);
    let batch = panel.view(&state).unwrap().all();
    panel.cancel(&state, &batch).unwrap();
    assert!(panel.items[MAT].good.is_some());
    assert_eq!(panel.counts.as_ref().map(|c| c.built), Some(1));
    let batch = panel.view(&state).unwrap().all();
    panel.clear(&state, &batch).unwrap();
    assert!(panel.items[MAT].good.is_none() && panel.counts.is_none());
}

#[test]
fn clearing_the_cache_rejects_late_reuse_without_erasing_options() {
    let (_dir, root, mut panel) = project();
    panel.items.get_mut(FOX).unwrap().skip_clips = true;
    assert_eq!(run(&mut panel, &root).built, 2);
    let stale = Batch::run(&root, vec![panel.items[FOX].request(FOX)]);
    panel.clear_cache();
    let counts = stale.apply(&mut panel.items);
    assert_eq!(
        (counts.discarded, counts.built, counts.reused, counts.failed),
        (1, 0, 0, 0)
    );
    assert!(panel.items[FOX].good.is_none() && panel.items[FOX].skip_clips);
}
