//! S6 的工程打开与独立 GPU 视口计量。均不代表编辑界面或窗口合成验收。

use crate::city::{Fixture, DISTRICTS, ENTITIES, MESHES, SCENE};
use crate::EditorState;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::{Duration, Instant};
mod list;
mod viewport;

thread_local! {
    static ALLOCATIONS: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
}

struct CountingAllocator;

fn count(pointer: *mut u8, size: usize) -> *mut u8 {
    if !pointer.is_null() {
        let _ = ALLOCATIONS.try_with(|counter| {
            if let Some((calls, bytes)) = counter.get() {
                counter.set(Some((calls + 1, bytes + size as u64)));
            }
        });
    }
    pointer
}

// SAFETY: 指针和布局原样交给 System。计数只访问不会分配的线程本地 Cell。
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

#[derive(Clone, Copy)]
struct Sample {
    elapsed: Duration,
    allocations: Option<(u64, u64)>,
}

fn measure<T>(track: bool, task: impl FnOnce() -> T) -> (T, Sample) {
    ALLOCATIONS.with(|counter| counter.set(track.then_some((0, 0))));
    let start = Instant::now();
    let result = task();
    let elapsed = start.elapsed();
    let allocations = ALLOCATIONS.with(|counter| counter.take());
    (
        result,
        Sample {
            elapsed,
            allocations,
        },
    )
}

fn report(label: &str, samples: &[Duration]) {
    assert!(!samples.is_empty());
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let percentile =
        |p: usize| sorted[(sorted.len() * p).div_ceil(100) - 1].as_secs_f64() * 1_000.0;
    println!(
        "s6 {label} n={} p50_ms={:.3} p95_ms={:.3} p99_ms={:.3} raw_ns={:?}",
        sorted.len(),
        percentile(50),
        percentile(95),
        percentile(99),
        samples.iter().map(Duration::as_nanos).collect::<Vec<_>>()
    );
}

fn report_alloc(label: &str, sample: Sample) {
    let (calls, bytes) = sample.allocations.unwrap();
    println!("s6 {label} rust_test_thread_alloc_calls={calls} rust_requested_bytes={bytes}");
}

#[cfg(windows)]
#[path = "../../../tests/support/process_memory.rs"]
mod process_memory;

#[cfg(windows)]
fn report_process_memory(stage: &str) {
    let counters = process_memory::read();
    println!("s6 {stage} process_working_set_bytes={} process_lifetime_peak_working_set_bytes={} process_lifetime_peak_commit_bytes={}",
        counters.working_set, counters.peak_working_set, counters.peak_pagefile_usage);
}

#[cfg(not(windows))]
fn report_process_memory(stage: &str) {
    println!("s6 {stage} process_working_set=unavailable");
}

fn benchmark_project_open() -> (Fixture, EditorState) {
    if cfg!(debug_assertions) {
        panic!("请用 --release 运行 S6");
    }
    report_process_memory("start");
    let fixture = Fixture::write();
    let fixture_bytes = std::fs::metadata(fixture.root.join(SCENE)).unwrap().len();
    println!("s6 fixture={} entities={ENTITIES} parents={} mesh_entities={MESHES} scene_file_bytes={fixture_bytes} initial_hash={:016x}",
        fixture.root.file_name().unwrap().to_string_lossy(), ENTITIES - DISTRICTS - 1, fixture.initial_hash);
    report_process_memory("after_fixture");

    // 生成和保存已结束。第一轮是刚写盘后的项目打开，不声称已经清空系统缓存。
    let mut opens = Vec::with_capacity(5);
    for _ in 0..5 {
        let (loaded, sample) = measure(false, || EditorState::open(&fixture.root).unwrap());
        assert_eq!(loaded.world().state_hash(), fixture.initial_hash);
        opens.push(sample.elapsed);
    }
    let (state, sample) = measure(true, || EditorState::open(&fixture.root).unwrap());
    assert_eq!(state.project_name(), Some("S6 Editor City"));
    assert_eq!(state.world().len(), ENTITIES);
    assert_eq!(state.world().state_hash(), fixture.initial_hash);
    report("project_open_post_write_and_warm_cache", &opens);
    report_alloc("project_open", sample);
    report_process_memory("after_load");
    (fixture, state)
}

#[test]
#[ignore = "S6 项目打开测试，使用 Release 串行运行"]
fn editor_city_50k_project_open() {
    benchmark_project_open();
}

#[test]
#[ignore = "S6 独立 GPU 视口，使用 Release 串行独占 GPU"]
fn editor_city_50k_viewport() {
    let (fixture, state) = benchmark_project_open();
    viewport::benchmark_viewport(&state, &fixture.root);
    assert_eq!(state.world().state_hash(), fixture.initial_hash);
}
