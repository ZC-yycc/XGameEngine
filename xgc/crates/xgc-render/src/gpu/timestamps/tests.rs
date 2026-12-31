//! S5 离开所有 LOD 范围时仍会清场景并执行色调映射。不能只量最后一个 pass。

use super::GpuContext;
use crate::{MeshCache, Renderer, ResourceDesc, ResourceUsage};
use xgc_world::World;

#[test]
fn long_capture_restarts_indices_on_a_new_set_and_rejects_overflow() {
    let Ok(mut gpu) = GpuContext::headless_with_timestamps() else {
        return;
    };
    assert!(gpu.begin_pass_timings(0).is_err());
    assert!(gpu.begin_pass_timings(super::PASS_LIMIT + 1).is_err());
    gpu.begin_pass_timings(super::PASSES_PER_SET + 1).unwrap();
    assert!(gpu.begin_pass_timings(1).is_err());
    let first = gpu.pass_timestamps("first").unwrap();
    for slot in 1..super::PASSES_PER_SET {
        let row = gpu.pass_timestamps("body").unwrap();
        assert!(std::ptr::eq(row.query_set, first.query_set));
        assert_eq!(row.end_of_pass_write_index, Some(2 * slot + 1));
    }
    let last = gpu.pass_timestamps("last").unwrap();
    assert!(!std::ptr::eq(last.query_set, first.query_set));
    assert_eq!(last.beginning_of_pass_write_index, Some(0));
    assert_eq!(last.end_of_pass_write_index, Some(1));
    assert!(gpu.pass_timestamps("extra").is_none());
    // 没有写入 GPU。溢出必须在回读前拒绝，下一次采集也不应保留标签。
    assert!(gpu.finish_pass_timings().is_err());
    gpu.begin_pass_timings(1).unwrap();
    assert!(gpu.finish_pass_timings().unwrap().is_empty());
}

#[test]
fn empty_scene_includes_clear_and_tone_map_in_gpu_span() {
    let Ok(mut gpu) = GpuContext::headless_with_timestamps() else {
        eprintln!("当前设备没有 GPU 时间戳，正式 S5 计量要求硬件适配器");
        return;
    };
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "timed-empty-scene",
            "rgba8unorm-srgb",
            128,
            72,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let mut renderer = Renderer::new(MeshCache::new("."));
    renderer.set_sample_count(1);
    gpu.begin_pass_timings(2).unwrap();
    let stats = renderer
        .render(&gpu, target.as_texture().unwrap(), &World::new())
        .unwrap();
    assert_eq!(stats.draws, 0);
    assert_eq!(stats.passes, 2);
    let mut calls = Vec::new();
    assert_eq!(gpu.drain_submission_timings(&mut calls), Some(2));
    assert_eq!(calls.first().unwrap().0, "tone_map");
    assert_eq!(gpu.drain_submission_timings(&mut calls), Some(2));
    assert_eq!(calls.len(), 1);
    let timings = gpu.finish_pass_timings().unwrap();
    assert_eq!(gpu.drain_submission_timings(&mut calls), None);
    assert_eq!(
        timings.iter().map(|pass| pass.label).collect::<Vec<_>>(),
        ["xgc-clear-scene-pass", "xgc-tone-map-pass"]
    );
    assert!(timings[1].end > timings[0].start);
}
