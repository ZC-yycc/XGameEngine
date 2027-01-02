//! 同地同镜头。一个视图常驻两区邻域的并集，一个视图在边界装入及释放实体。
//! 两者各自保留 TAA 历史，开关雨湿着色器分别往返 X、Z 边界。
use super::*;
use xgc_asset::content_digest;
use xgc_render::TaaSettings;

const RAIN: &str = include_str!("../../../xgc-render/examples/rain.wgsl");

pub(super) fn check(root: &Path) {
    let bytes = std::fs::read(root.join("fixture.json")).unwrap();
    let entries: Vec<Entry> = serde_json::from_slice(&bytes).unwrap();
    let gpu = GpuContext::headless().unwrap();
    let mut runs = Vec::new();
    // 第二组分别在 783 → 784 和 −777 → −776 跨过八单元重复周期。
    for origin in [cell([192, 192]), cell([320, 704])] {
        for axis in [0, 2] {
            for wet in [false, true] {
                runs.push(traverse(&gpu, root, &entries, origin, axis, wet));
            }
        }
    }
    println!(
        "{}",
        json!({"source":content_digest(&bytes),"rain":content_digest(RAIN.as_bytes()),
        "gpu":gpu.adapter_info().name, "backend":format!("{:?}",gpu.adapter_info().backend),"runs":runs})
    );
}

fn traverse(
    gpu: &GpuContext,
    root: &Path,
    entries: &[Entry],
    a: WorldCell,
    axis: usize,
    wet: bool,
) -> serde_json::Value {
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "motion",
            "rgba8unorm",
            320,
            180,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let texture = target.as_texture().unwrap();
    let b = WorldCell {
        x: a.x + i32::from(axis == 0),
        z: a.z + i32::from(axis == 2),
    };
    let mut views = [false, true].map(|streamed| {
        let (mut sim, mut stream, camera) = prepare(root, entries, a, 0);
        let mut init = near(a);
        if !streamed {
            init.extend(near(b));
        }
        stream.request(a, init).unwrap();
        stream.wait_ready().unwrap();
        stream.try_commit(&mut sim).unwrap().unwrap();
        if streamed {
            stream.request(b, near(b)).unwrap();
        }
        let mut renderer = Renderer::new(MeshCache::new(root));
        renderer.set_taa(TaaSettings {
            enabled: true,
            ..Default::default()
        });
        if wet {
            renderer.set_surface_shader(gpu, "rain.wgsl", RAIN).unwrap();
        }
        (sim, stream, camera, renderer)
    });
    let mut frames = Vec::new();
    let mut previous = Vec::new();
    for i in 0..64 {
        let position = 128. + (i.min(63 - i) as f32 - 15.5) * 0.5;
        let here = if position < 128. { a } else { b };
        let road = entries.iter().find(|r| r.cell == here).unwrap().first;
        let mut images = [Vec::new(), Vec::new()];
        let mut draws = Vec::new();
        for (k, (sim, stream, camera, renderer)) in views.iter_mut().enumerate() {
            if k == 1 && sim.world().origin() != here {
                stream.wait_ready().unwrap();
                stream.try_commit(sim).unwrap().unwrap();
                if here == b {
                    stream.request(a, near(a)).unwrap();
                }
            }
            let mut eye = [64.25, 32., 64.25];
            eye[axis] = position + a.relative_to(sim.world().origin())[axis] as f32;
            sim.world_mut()
                .get_mut::<Transform>(*camera)
                .unwrap()
                .position = eye;
            sim.advance_with(vec![], |_| {}).unwrap();
            let w = sim.world();
            let hit = w
                .raycast(&RaycastQuery {
                    origin: eye,
                    direction: [0., -1., 0.],
                    max_distance: 40.,
                    exclude_entity: None,
                    layer_mask: None,
                })
                .expect("路面");
            assert_eq!(hit.entity, Some(EntityId::from_raw(road)));
            assert!((hit.distance - 32.).abs() < 0.001);
            assert_eq!(w.len(), 1 + [12, 9][k] * COUNT as usize);
            let stats = renderer.render(gpu, texture, w).unwrap();
            assert_eq!(stats.directional_shadow_passes, 4);
            assert!(!renderer.taa_reprojection_is_reset());
            draws.push((stats.draw_calls, stats.directional_shadow_draw_calls));
            images[k] = gpu.read_texture_rgba8(texture, 320, 180).unwrap();
        }
        let mut total = 0u64;
        let mut motion = 0u64;
        let mut peak = 0i32;
        let mut deltas = Vec::with_capacity(320 * 180 * 3);
        for (j, (&p, &q)) in images[0].iter().zip(&images[1]).enumerate() {
            if j % 4 == 3 {
                continue;
            }
            let d = i32::from(p) - i32::from(q);
            peak = peak.max(d.abs());
            total += u64::from(d.unsigned_abs());
            if let Some(&old) = previous.get(deltas.len()) {
                let error: i32 = d - old;
                motion += u64::from(error.unsigned_abs());
            }
            deltas.push(d);
        }
        frames.push(json!({"frame":i,"origin":here,"road":road,"draws":draws,
            "hashes":images.each_ref().map(|p|content_digest(p)),"total":total,"motion":motion,"peak":peak}));
        previous = deltas;
    }
    assert_eq!(views[1].1.stats().activated, 15);
    assert_eq!(views[1].1.stats().unloaded, 6);
    json!({"axis":axis,"wet":wet,"frames":frames,"stream":views[1].1.stats()})
}
