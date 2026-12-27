//! S1 各实际 wgpu pass 与设备时钟上的整帧区间。

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{json, Value};
use xgc_render::{GpuContext, Renderer};
use xgc_world::{MeshRenderer, World};

use super::{assert_frame, distribution, CSM_CASCADES};

pub(super) fn measure(
    context: &mut GpuContext,
    renderer: &mut Renderer,
    target: &wgpu::Texture,
    world: &World,
    samples: usize,
    msaa: u32,
) -> Value {
    let mut expected: Vec<_> = (0..CSM_CASCADES)
        .map(|cascade| (format!("directional_cascade_{cascade}"), "xgc-shadow-pass"))
        .collect();
    expected.push(("instanced".to_string(), "xgc-instanced-pass"));
    if msaa > 1 {
        expected.push(("msaa_resolve".to_string(), "xgc-msaa-resolve-pass"));
    }
    expected.push(("tone_map".to_string(), "xgc-tone-map-pass"));
    let stride = expected.len();
    let pass_count = samples.checked_mul(stride).unwrap();
    context
        .begin_pass_timings(pass_count.try_into().unwrap())
        .unwrap();
    let instances = world.count::<MeshRenderer>();
    for _ in 0..samples {
        let stats = renderer.render(context, target, world).unwrap();
        assert_frame(stats, instances);
        assert_eq!(stats.directional_shadow_passes, CSM_CASCADES);
        // 沿用墙钟用例的逐帧等待，整批结束后统一回读查询。
        context.device().poll(wgpu::Maintain::Wait);
    }
    let timings = context.finish_pass_timings().unwrap();
    assert_eq!(timings.len(), pass_count);
    let mut by_pass = vec![Vec::with_capacity(samples); stride];
    let mut offsets = Vec::with_capacity(samples);
    let mut sums = Vec::with_capacity(samples);
    let mut spans = Vec::with_capacity(samples);
    for frame in timings.chunks_exact(stride) {
        let mut sum = Duration::ZERO;
        for ((timing, (_, label)), durations) in frame.iter().zip(&expected).zip(&mut by_pass) {
            assert_eq!(timing.label, *label);
            let duration = timing.end - timing.start;
            sum += duration;
            durations.push(duration);
        }
        assert!(!sum.is_zero(), "S1 GPU 时间戳应覆盖实际工作");
        sums.push(sum);
        let start = frame.iter().map(|timing| timing.start).min().unwrap();
        let end = frame.iter().map(|timing| timing.end).max().unwrap();
        // 仅有各通道时长无法复核通道间隙或重叠。按实际编码顺序保留相对起点。
        offsets.push(
            frame
                .iter()
                .map(|timing| (timing.start - start).as_nanos())
                .collect::<Vec<_>>(),
        );
        spans.push(end - start);
    }
    let passes: BTreeMap<_, _> = expected
        .into_iter()
        .zip(by_pass)
        .map(|((name, _), times)| (name, distribution(&times)))
        .collect();
    json!({
        "timestamp_period_ns": context.queue().get_timestamp_period(),
        "passes_per_frame": stride,
        "offsets_ns": offsets,
        "pass_ms": passes,
        "pass_sum_ms": distribution(&sums),
        "first_begin_to_last_end_ms": distribution(&spans),
    })
}
