//! 同一批 Lua 脚本运行时，对照场景目录绑定前后的无请求固定步。

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use xgc_base::{scene_catalog::SceneCatalog, EntityId};
use xgc_host::{asset_paths, ScriptedRunner};
use xgc_world::{Script, Transform, World};

const ENTITIES: usize = 4096;
const WARMUP: u64 = 32;
const STEPS: usize = 60;
const PAIRS: usize = 5;
const SCENE: &str = "scenes/idle.json";
const SCRIPT_PATH: &str = "scene_idle.lua";
const SOURCE: &str = r#"
local M = {}
local updates = 0

function M.update(batch)
    assert(batch:len() == 4096)
    updates = updates + 1
    batch:entity(1):set("core.transform.position", {x = 0, y = updates, z = updates * 2})
end

return M
"#;

thread_local! {
    static ALLOCATIONS: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
}

struct CountingAllocator;

fn count(pointer: *mut u8, bytes: usize) -> *mut u8 {
    if !pointer.is_null() {
        let _ = ALLOCATIONS.try_with(|counter| {
            if let Some((calls, total)) = counter.get() {
                counter.set(Some((calls + 1, total + bytes as u64)));
            }
        });
    }
    pointer
}

// SAFETY: 转发 System 的指针和布局。计数只读取线程本地数据，不访问分配的内存。
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(unsafe { System.alloc(layout) }, layout.size())
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(unsafe { System.alloc_zeroed(layout) }, layout.size())
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(unsafe { System.realloc(pointer, layout, size) }, size)
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

struct ScriptRoot(PathBuf);

impl ScriptRoot {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("xgc_scene_idle_{}_{nonce}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        let root = Self(path);
        std::fs::write(root.0.join(SCRIPT_PATH), SOURCE).unwrap();
        root
    }
}

impl Drop for ScriptRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn make_world() -> World {
    let mut world = World::new();
    for index in 0..ENTITIES {
        world.spawn((
            Transform {
                position: [index as f32, 0.0, 0.0],
                ..Transform::default()
            },
            Script {
                paths: vec![SCRIPT_PATH.into()],
            },
        ));
    }
    world
}

fn assert_checkpoint(
    runner: &ScriptedRunner,
    initial_revision: u64,
    updates: u64,
    scene: Option<&str>,
) -> u64 {
    assert_eq!(runner.scene_generation(), 0);
    assert_eq!(runner.current_scene().as_deref(), scene);
    assert_eq!(runner.script_count(), ENTITIES);
    let world = runner.world();
    assert_eq!(world.len(), ENTITIES);
    assert_eq!(world.next_entity_id().raw(), ENTITIES as u64);
    let revision = initial_revision + updates;
    assert_eq!(world.revision(), revision);
    let id = EntityId::from_raw(0);
    assert_eq!(world.entity_revision(id), Some(revision));
    let position = world
        .get::<Transform>(world.key(id).unwrap())
        .unwrap()
        .position;
    let tick = updates as f32;
    assert_eq!(position, [0.0, tick, tick * 2.0]);
    world.state_hash()
}

fn compare_windows<T>(mut measure: impl FnMut(&mut ScriptedRunner, u64) -> T) -> Vec<[T; 2]> {
    let root = ScriptRoot::new();
    let assets = asset_paths(Some(&root.0), &[]);
    let (mut unbound, _) = ScriptedRunner::with_assets(make_world(), assets.clone());
    let (mut bound, _) = ScriptedRunner::with_assets(make_world(), assets);
    let mut catalog = SceneCatalog::from_world_paths(SCENE, [SCENE, "scenes/other.json"]);
    catalog.build_order.push(SCENE.into());
    catalog.validate().unwrap();
    let next_entity_id = bound.world().next_entity_id().raw();
    bound.set_scene_source(catalog, SCENE.into(), next_entity_id, |_| {
        panic!("无场景请求时不得调用加载器")
    });

    let initial = unbound.world().world_data();
    assert_eq!(initial, bound.world().world_data());
    let initial_hash = unbound.world().state_hash();
    assert_eq!(initial_hash, bound.world().state_hash());
    let dt = unbound.fixed_dt();
    assert_eq!(dt.to_bits(), bound.fixed_dt().to_bits());
    println!(
        "scene_idle entities={ENTITIES} lua_modules=1 mounts={ENTITIES} lua_writes_per_step=1 warmup_steps={WARMUP} steps_per_window={STEPS} pairs={PAIRS} order=AB,BA,AB,BA,AB fixed_dt_s={dt:.9} debug_assertions={} initial_hash={initial_hash:016x}",
        cfg!(debug_assertions),
    );
    println!("scene_idle scope=single-thread ScriptedRunner::step on CPU, no window input, GPU, or audio device; A=unbound B=bound, no scene requests");

    for frame in 0..WARMUP {
        assert_eq!(unbound.step().unwrap(), frame);
        assert_eq!(bound.step().unwrap(), frame);
    }
    let warm_hash = assert_checkpoint(&unbound, initial.revision, WARMUP, None);
    assert_eq!(
        warm_hash,
        assert_checkpoint(&bound, initial.revision, WARMUP, Some(SCENE))
    );
    assert_ne!(initial_hash, warm_hash);
    println!("scene_idle warm_hash={warm_hash:016x}");

    let mut windows = Vec::with_capacity(PAIRS);
    let mut previous_hash = warm_hash;
    for pair in 0..PAIRS {
        let first = WARMUP + (pair * STEPS) as u64;
        let next = first + STEPS as u64;
        let samples = if pair % 2 == 0 {
            [measure(&mut unbound, first), measure(&mut bound, first)]
        } else {
            let b = measure(&mut bound, first);
            [measure(&mut unbound, first), b]
        };
        let hash = assert_checkpoint(&unbound, initial.revision, next, None);
        assert_eq!(
            hash,
            assert_checkpoint(&bound, initial.revision, next, Some(SCENE))
        );
        assert_ne!(hash, previous_hash);
        previous_hash = hash;
        windows.push(samples);
        println!("scene_idle pair={} first_frame={first} last_frame={} end_hash={hash:016x} end_revision={}", pair + 1, next - 1, initial.revision + next);
    }
    assert_eq!(unbound.world().world_data(), bound.world().world_data());
    windows
}

#[test]
fn scene_binding_adds_no_idle_step_allocations() {
    let windows = compare_windows(|runner, first| {
        // 预热和状态对表都在采样区间外。计成功的 Rust alloc / alloc_zeroed / realloc，
        // realloc 计新块请求字节。Lua 的 C 堆和其它线程不经过本计数。
        ALLOCATIONS.with(|counter| counter.set(Some((0, 0))));
        for offset in 0..STEPS as u64 {
            assert_eq!(runner.step().unwrap(), first + offset);
        }
        ALLOCATIONS.with(|counter| counter.take().unwrap())
    });
    println!("scene_idle allocation_scope=current_thread_rust_successful_requests requested_bytes=true lua_c_heap=unmeasured");
    for (index, [a, b]) in windows.iter().enumerate() {
        println!(
            "scene_idle pair={} A_alloc_calls_bytes={a:?} B_alloc_calls_bytes={b:?}",
            index + 1
        );
    }
    for (index, [a, b]) in windows.iter().enumerate() {
        assert_eq!(a, b, "第 {} 对窗口的分配请求数或字节变了", index + 1);
    }
}

#[test]
#[ignore = "无场景请求实测，使用 Release 和单测试线程运行"]
fn scene_idle_step_latency() {
    let windows = compare_windows(|runner, first| {
        let mut elapsed_ns = [0; STEPS];
        for (offset, sample) in elapsed_ns.iter_mut().enumerate() {
            let start = Instant::now();
            let frame = runner.step().unwrap();
            *sample = start.elapsed().as_nanos();
            assert_eq!(frame, first + offset as u64);
        }
        elapsed_ns
    });
    for (arm, label) in ["A", "B"].into_iter().enumerate() {
        let mut all_ns = Vec::with_capacity(PAIRS * STEPS);
        for (index, pair) in windows.iter().enumerate() {
            let raw_ns = &pair[arm];
            println!(
                "scene_idle pair={} arm={label} raw_ns={raw_ns:?}",
                index + 1
            );
            all_ns.extend_from_slice(raw_ns);
        }
        all_ns.sort_unstable();
        // 采用最近秩，原始纳秒保留每个窗口内的帧顺序。
        let percentile = |rank: usize| all_ns[(all_ns.len() * rank).div_ceil(100) - 1];
        println!(
            "scene_idle arm={label} samples={} p50_ns={} p99_ns={} min_ns={} max_ns={}",
            all_ns.len(),
            percentile(50),
            percentile(99),
            all_ns[0],
            all_ns[all_ns.len() - 1],
        );
    }
}
