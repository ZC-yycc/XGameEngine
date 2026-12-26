//! M5 批量模型导入。只计从空缓存读盘到场景包围盒返回的墙钟时间。
//! 同一份探针也复制到改前版本，直接观测领取 RGBA8 缓冲的线程。

#[path = "support/textured_glb.rs"]
mod textured_glb;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use textured_glb::{model, verify_models, write_models};
use xgc_render::{scene_bounds, MeshCache};
use xgc_world::{GlobalTransform, MeshRenderer, World};

const COUNT: usize = 64;
const EDGE: usize = 2048;
const SIZE: usize = EDGE * EDGE * 4;
const SMALL: usize = 192; // 避开解码器内部 64 KiB 临时缓冲。

static SAMPLE: AtomicUsize = AtomicUsize::new(0);
static WORKERS: AtomicUsize = AtomicUsize::new(0);
static IMAGES: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    static LAST: Cell<usize> = const { Cell::new(0) };
}

struct DecoderProbe;

fn count(ptr: *mut u8, size: usize) -> *mut u8 {
    if !ptr.is_null() && (size == SIZE || size == SMALL * SMALL * 4) {
        let sample = SAMPLE.load(Relaxed);
        if sample != 0 && size == sample {
            IMAGES.fetch_add(1, Relaxed);
            LAST.with(|last| {
                if last.replace(sample) != sample {
                    WORKERS.fetch_add(1, Relaxed);
                }
            });
        }
    }
    ptr
}

// SAFETY: 原样转发 System 的指针和布局。只用无分配的线程局部计数，不解引用缓冲。
unsafe impl GlobalAlloc for DecoderProbe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(unsafe { System.alloc(layout) }, layout.size())
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(unsafe { System.alloc_zeroed(layout) }, layout.size())
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: DecoderProbe = DecoderProbe;

fn root() -> PathBuf {
    std::env::var_os("XGC_IMPORT_FIXTURE")
        .expect("使用 bench/gate.py 准备共享输入")
        .into()
}

#[test]
#[ignore = "只在独立临时目录生成一次，两份 Release 进程共读"]
fn prepare_import_assets() {
    let root = root();
    std::fs::create_dir(&root).unwrap();
    write_models(&root, COUNT, EDGE);
    assert!(verify_models(&root, COUNT, EDGE) >= 1 << 30);
}

fn import(
    root: &Path,
    count: usize,
    edge: usize,
    samples: usize,
) -> (Vec<std::time::Duration>, usize) {
    let mut world = World::new();
    for i in 0..count {
        world.spawn((
            GlobalTransform {
                position: [i as f32, 0.0, 0.0],
                ..GlobalTransform::default()
            },
            MeshRenderer { model: model(i) },
        ));
    }
    let mut times = Vec::new();
    let mut workers = None;
    for _ in 0..samples {
        let mut meshes = MeshCache::new(root);
        // 全部保留用于逐字节验算。每轮换空缓存，杜绝用上轮的解码结果。
        meshes.set_budget_bytes(count * (edge * edge * 4 + 4096));
        WORKERS.store(0, Relaxed);
        IMAGES.store(0, Relaxed);
        LAST.with(|last| last.set(0));
        SAMPLE.store(edge * edge * 4, Relaxed);
        let start = Instant::now();
        let bounds = scene_bounds(&world, &mut meshes).unwrap().unwrap();
        times.push(start.elapsed());
        SAMPLE.store(0, Relaxed);
        let threads = WORKERS.load(Relaxed);
        assert_eq!(*workers.get_or_insert(threads), threads);
        assert_eq!(IMAGES.load(Relaxed), count);
        assert_eq!(bounds.min, [-5.0, -3.0, 0.0]);
        assert_eq!(bounds.max, [count as f32 + 4.0, 3.0, 0.0]);
        assert_eq!(meshes.len(), count);
        assert!(meshes.drain_evicted().is_empty());
        for i in 0..count {
            let mesh = meshes.get(&model(i)).unwrap().unwrap();
            assert_eq!(
                mesh.positions,
                [
                    [-5.0, -3.0, 0.0],
                    [5.0, -3.0, 0.0],
                    [5.0, 3.0, 0.0],
                    [-5.0, 3.0, 0.0]
                ]
            );
            assert_eq!(mesh.indices, [0, 1, 2, 0, 2, 3]);
            assert_eq!(mesh.uvs, [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
            assert_eq!(mesh.normals, [[0.0, 0.0, 1.0]; 4]);
            let image = mesh.texture.as_ref().unwrap();
            assert_eq!((image.width, image.height), (edge as u32, edge as u32));
            assert_eq!(image.rgba.len(), edge * edge * 4);
            // 夹具的低三位每八行重复。按独立算出的八行逐块校对全部像素。
            let mut tile = Vec::with_capacity(8 * edge * 4);
            for y in 0..8 {
                for x in 0..edge {
                    let shade = ((x ^ y ^ (x * y)) & 7) as u8;
                    tile.extend_from_slice(&[
                        50 + (i % 4) as u8 * 52 + shade,
                        50 + (i / 4 % 4) as u8 * 52 + shade,
                        48 + (i / 16) as u8 * 24 + shade,
                        255,
                    ]);
                }
            }
            assert!(image.rgba.chunks(tile.len()).all(|block| block == tile));
        }
    }
    times.sort_unstable();
    (times, workers.unwrap())
}

#[test]
fn independent_models_are_decoded_on_four_threads() {
    let path = std::env::temp_dir().join(format!("xgc-import-smoke-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    write_models(&path, 8, SMALL);
    let (_, threads) = import(&path, 8, SMALL, 1);
    std::fs::remove_dir_all(path).unwrap();
    assert_eq!(threads, 4);
}

#[test]
#[ignore = "由 bench/gate.py 准备 1 GiB 模型并交替运行"]
fn import_1gb() {
    if cfg!(debug_assertions) {
        panic!("导入计时需要 Release");
    }
    let root = root();
    let bytes = verify_models(&root, COUNT, EDGE);
    assert!(bytes >= 1 << 30);
    let (samples, workers) = import(&root, COUNT, EDGE, 9);
    println!(
        "M5 import_1gb models={COUNT} source={bytes} rgba={} workers={workers} median={:?} min={:?} max={:?} samples={samples:?}",
        SIZE * COUNT, samples[4], samples[0], samples[8]
    );
}
