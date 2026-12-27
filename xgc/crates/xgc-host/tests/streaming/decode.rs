//! 只在 S5 启用。预取失败后同步再读可能成功，进程退出后的复读也可能已变。
//! 每个分区各留首次预取、首次同步解码的失败输入，诊断落盘失败不能覆盖解码错误。

use super::{restore, scene, write_assets, SMOKE};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};
use xgc_render::{MeshCache, Renderer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Source {
    Prefetch,
    Sync,
}

impl Source {
    fn directory(self) -> &'static str {
        match self {
            Self::Prefetch => "prefetch",
            Self::Sync => "sync",
        }
    }
}

pub(super) type Failures = Arc<Mutex<BTreeMap<(String, Source), String>>>;

pub(super) fn watch(meshes: &mut MeshCache, run: &Path) -> Failures {
    let failures = Failures::default();
    let observed = failures.clone();
    let inputs = run.join("decode-input");
    // S5 在本线程创建缓存并执行所有可见模型的同步读取。预取线程的名字只供诊断。
    let owner = std::thread::current().id();
    meshes.on_glb_decode_error(move |model, bytes, error| {
        let thread = std::thread::current();
        let source = if thread.id() == owner {
            Source::Sync
        } else {
            Source::Prefetch
        };
        observed
            .lock()
            .unwrap()
            .entry((model.to_owned(), source))
            .or_insert_with(|| {
                let worker = thread.name().unwrap_or("unnamed");
                let stage = source.directory();
                let detail = format!("worker={worker} stage={stage} error={error}");
                let _ = writeln!(std::io::stderr(), "S5 decode_failed model={model} {detail}");
                // S5 夹具只会生成独立文件名。磁盘满时仍要让原始错误进入验收结果。
                let save = || {
                    let directory = inputs.join(stage);
                    fs::create_dir_all(&directory)?;
                    let name = Path::new(model)
                        .file_name()
                        .ok_or(std::io::ErrorKind::InvalidInput)?;
                    fs::File::create_new(directory.join(name))?.write_all(bytes)
                };
                if let Err(err) = save() {
                    let _ = writeln!(
                        std::io::stderr(),
                        "S5 保存 {model} 的 {stage} 原文失败：{err}"
                    );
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
        .get(&("zone-000.glb".into(), Source::Prefetch))
        .expect("后台读到的坏模型不能被冷却记账吞掉");
    assert!(log.contains("worker=xgc-upload"), "{log}");
    assert!(log.contains("CRC error"), "{log}");
    assert_eq!(
        fs::read(dir.0.join("decode-input/prefetch/zone-000.glb")).unwrap(),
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
        fs::read(dir.0.join("decode-input/sync").join(other)).unwrap(),
        b"second zone"
    );
    let log = errors
        .get(&("zone-000.glb".into(), Source::Sync))
        .expect("同步读恢复后本轮仍须失败");
    assert!(log.contains("CRC error"), "{log}");
    assert_eq!(
        fs::read(dir.0.join("decode-input/sync/zone-000.glb")).unwrap(),
        bytes
    );
}

#[test]
fn prefetch_and_sync_keep_separate_inputs_for_the_same_zone() {
    let dir = scratch::Scratch::new();
    let (mut meshes, first) = damaged_fixture(&dir.0);
    let failure = watch(&mut meshes, &dir.0);
    let model = "zone-000.glb";
    let path = meshes.root().join(model);
    // 分区 67 的预取与同步解码报了两个 CRC。让同一缓存先后读到两份不同的坏输入。
    std::thread::scope(|scope| {
        scope.spawn(|| assert!(meshes.get(model).is_err()));
    });
    let mut second = first.clone();
    let idat = second.windows(4).position(|part| part == b"IDAT").unwrap();
    second[idat + 129] ^= 16;
    fs::write(&path, &second).unwrap();
    assert!(meshes.get(model).is_err());
    fs::write(&path, b"third failure").unwrap();
    assert!(meshes.get(model).is_err());
    assert_eq!(failure.lock().unwrap().len(), 2);
    let root = dir.0.join("decode-input");
    assert_eq!(fs::read(root.join("prefetch").join(model)).unwrap(), first);
    assert_eq!(fs::read(root.join("sync").join(model)).unwrap(), second);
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
    assert!(failure.lock().unwrap()[&("zone-000.glb".into(), Source::Sync)].ends_with(&err));
    assert_eq!(fs::read(path).unwrap(), b"occupied");
}
