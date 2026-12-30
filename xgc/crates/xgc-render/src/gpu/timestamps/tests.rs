//! S5 离开所有 LOD 范围时仍会清场景并执行色调映射。不能只量最后一个 pass。

use super::GpuContext;
use crate::{MeshCache, Renderer, ResourceDesc, ResourceUsage};
use xgc_world::World;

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
    let timings = gpu.finish_pass_timings().unwrap();
    assert_eq!(
        timings
            .iter()
            .map(|pass| pass.label.as_ref())
            .collect::<Vec<_>>(),
        ["xgc-clear-scene-pass", "xgc-tone-map-pass"]
    );
    assert!(timings[1].end > timings[0].start);
}
