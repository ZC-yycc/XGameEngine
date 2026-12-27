//! 只在 S5 启用。预取失败后同步再读可能成功，进程退出后的复读也可能已变。
//! 每个分区限留第一份失败输入，诊断落盘失败不能覆盖解码错误。

use super::{restore, scene, write_assets, SMOKE};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};
use xgc_render::{MeshCache, Renderer};

pub(super) type Failures = Arc<Mutex<BTreeMap<String, String>>>;

pub(super) fn watch(meshes: &mut MeshCache, run: &Path) -> Failures {
    let failures = Failures::default();
    let observed = failures.clone();
    let inputs = run.join("decode-input");
    meshes.on_glb_decode_error(move |model, bytes, error| {
        // 同一分区的同步重读可能报另一个错。另一分区的首错仍要单独保留。
        observed
            .lock()
            .unwrap()
            .entry(model.to_owned())
            .or_insert_with(|| {
                let thread = std::thread::current();
                let worker = thread.name().unwrap_or("unnamed");
                let detail = format!("worker={worker} error={error}");
                let _ = writeln!(std::io::stderr(), "S5 decode_failed model={model} {detail}");
                // S5 夹具只会生成独立文件名。磁盘满时仍要让原始错误进入验收结果。
                let save = || {
                    fs::create_dir_all(&inputs)?;
                    let name = Path::new(model)
                        .file_name()
                        .ok_or(std::io::ErrorKind::InvalidInput)?;
                    fs::File::create_new(inputs.join(name))?.write_all(bytes)
                };
                if let Err(err) = save() {
                    let _ = writeln!(std::io::stderr(), "S5 保存首次解码输入失败：{err}");
                }
                detail
            });
    });
    failures
}

#[path = "../../../../tests/support/scratch.rs"]
mod scratch;

fn damaged_fixture(run: &Path) -> (MeshCache, Vec<u8>) {
    let root = run.join("assets");
    write_assets(&root, SMOKE);
    let path = root.join("zone-000.glb");
    let mut bytes = fs::read(&path).unwrap();
    let idat = bytes.windows(4).position(|part| part == b"IDAT").unwrap();
    bytes[idat + 128] ^= 8;
    fs::write(path, &bytes).unwrap();
    (MeshCache::new(root), bytes)
}

#[test]
fn prefetch_failure_is_visible_before_gpu_binding() {
    let dir = scratch::Scratch::new();
    let (mut meshes, bytes) = damaged_fixture(&dir.0);
    let failure = watch(&mut meshes, &dir.0);
    let world = restore(&scene(SMOKE).0);
    let renderer = Renderer::for_game(meshes, &world, Default::default());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while failure.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    drop(renderer);
    let errors = failure.lock().unwrap();
    let log = errors
        .get("zone-000.glb")
        .expect("后台读到的坏模型不能被冷却记账吞掉");
    assert!(log.contains("worker=xgc-upload"), "{log}");
    assert!(log.contains("CRC error"), "{log}");
    assert_eq!(
        fs::read(dir.0.join("decode-input/zone-000.glb")).unwrap(),
        bytes
    );
}

#[test]
fn later_reads_cannot_replace_the_first_decode_or_hide_its_failure() {
    let dir = scratch::Scratch::new();
    let (mut meshes, bytes) = damaged_fixture(&dir.0);
    let failure = watch(&mut meshes, &dir.0);
    let model = "zone-000.glb";
    let path = meshes.root().join(model);
    assert!(meshes
        .get(model)
        .err()
        .unwrap()
        .to_string()
        .contains("CRC error"));
    fs::write(&path, b"another failure").unwrap();
    assert!(meshes.get(model).is_err());
    fs::copy(meshes.root().join("zone-001.glb"), path).unwrap();
    assert!(meshes.get(model).unwrap().is_some());
    let other = "zone-002.glb";
    fs::write(meshes.root().join(other), b"second zone").unwrap();
    assert!(meshes.get(other).is_err());
    let errors = failure.lock().unwrap();
    assert_eq!(errors.len(), 2);
    assert_eq!(
        fs::read(dir.0.join("decode-input").join(other)).unwrap(),
        b"second zone"
    );
    let log = errors
        .get("zone-000.glb")
        .expect("同步读恢复后本轮仍须失败");
    assert!(log.contains("CRC error"), "{log}");
    assert_eq!(
        fs::read(dir.0.join("decode-input/zone-000.glb")).unwrap(),
        bytes
    );
}

#[test]
fn unavailable_diagnostic_path_preserves_the_decode_error() {
    let dir = scratch::Scratch::new();
    let (mut meshes, _) = damaged_fixture(&dir.0);
    let failure = watch(&mut meshes, &dir.0);
    let path = dir.0.join("decode-input");
    fs::write(&path, b"occupied").unwrap();
    let err = meshes.get("zone-000.glb").err().unwrap().to_string();
    assert!(err.contains("CRC error"), "{err}");
    assert!(failure.lock().unwrap()["zone-000.glb"].ends_with(&err));
    assert_eq!(fs::read(path).unwrap(), b"occupied");
}
