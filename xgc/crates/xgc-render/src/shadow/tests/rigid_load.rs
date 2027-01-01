//! 单独计量投射体分组的范围、实例与矩阵写入。与实窗分开运行，不含世界更新和设备调用。
use crate::{
    draw::build_draw_list, frame_color::compose_colors, shot::Bounds, Mesh, MeshCache, Renderer,
};
use std::{fs, path::Path, time::Instant};
use xgc_world::{GlobalTransform, MeshRenderer, World};

const BODIES: usize = 32_768;
const WARM: usize = 24;
const FRAMES: usize = 100;

fn run(root: &Path, threads: usize, offset: bool) {
    let mut world = World::new();
    let mut meshes = MeshCache::new(".");
    let mut local = Vec::new();
    for (key, mut mesh) in [
        ("box", Mesh::cube()),
        ("barrel", Mesh::cylinder()),
        ("orb", Mesh::sphere()),
    ] {
        if offset {
            for point in &mut mesh.positions {
                point[0] += 0.1875;
                point[1] -= 0.75;
            }
        }
        let b = Bounds::from_mesh(&mesh).unwrap();
        assert_eq!(b.min == b.max.map(|x| -x), !offset);
        local.push(b);
        assert!(meshes.insert_prefetched(key, mesh));
    }
    for i in 0..=BODIES {
        world.spawn((
            GlobalTransform::default(),
            MeshRenderer {
                model: ["box", "barrel", "orb"][i % 3].into(),
            },
        ));
    }
    let mut list = build_draw_list(&world);
    let models = compose_colors(&mut meshes, &mut list, None, true).unwrap();
    let groups = models.rigid.as_ref().unwrap();
    assert_eq!(groups.len(), 3);
    let mut renderer = Renderer::new(MeshCache::new("."));
    renderer.set_parallel_threads(threads).unwrap();
    let mut stream = Vec::new();
    let mut casters = Vec::new();
    let mut chunks = Vec::new();
    let mut rows = Vec::with_capacity(FRAMES);
    let label = format!("{threads}-{}", u8::from(offset));
    for f in 0..WARM + FRAMES {
        for (i, item) in list.items.iter_mut().enumerate() {
            let (s, c) = ((i as f32 * 0.019) + f as f32 * 0.037).sin_cos();
            item.transform = crate::camera::model_matrix(&GlobalTransform {
                position: [(i % 256) as f32 - 128., (i / 256) as f32 + s, c * 5.],
                rotation: [0., s, 0., c],
                scale: [if i % 5 == 0 { -0.875 } else { 0.875 }, 1.25, 0.5],
            });
        }
        renderer.workers.begin_view();
        #[cfg(windows)]
        let cycles = crate::thread_time::sample()[0];
        let start = Instant::now();
        let scene = models
            .pack_and_bound(
                &meshes,
                &list,
                (&mut stream, &mut casters),
                &mut chunks,
                &renderer.workers,
                None,
            )
            .unwrap();
        let ns = start.elapsed().as_nanos() as u64;
        #[cfg(windows)]
        let cycles = crate::thread_time::sample()[0] - cycles;
        #[cfg(not(windows))]
        let cycles = 0u64;
        std::hint::black_box((&stream, &casters, &chunks, scene));
        assert_eq!(stream.len(), (BODIES + 1) * 96);
        assert_eq!(casters.len(), (BODIES + 1) * 64);
        if f >= WARM {
            rows.push([ns, cycles, u64::from(renderer.last_view_workers())]);
        }
        if f == WARM + FRAMES - 1 {
            // 不使用被测的端点算法作参考，独立变换八角，检查每个小组和整场景。
            let mut all = Bounds::EMPTY;
            let mut expected = Vec::new();
            for (group, b) in groups.iter().zip(&local) {
                for part in group.chunks(crate::visibility::CASTER_GROUP) {
                    let mut cover = Bounds::EMPTY;
                    for &i in part {
                        cover.union(&b.transformed(list.items[i as usize].transform));
                    }
                    all.union(&cover);
                    expected.push(cover);
                }
            }
            assert_eq!(all, scene);
            assert_eq!(chunks, expected);
            let boxes: Vec<_> = chunks
                .iter()
                .flat_map(|b| b.min.into_iter().chain(b.max))
                .flat_map(f32::to_le_bytes)
                .collect();
            fs::write(root.join(format!("{label}.bounds")), boxes).unwrap();
            fs::write(root.join(format!("{label}.main")), &stream).unwrap();
            fs::write(root.join(format!("{label}.depth")), &casters).unwrap();
        }
    }
    fs::write(
        root.join(format!("{label}.json")),
        serde_json::to_vec(&rows).unwrap(),
    )
    .unwrap();
}

#[test]
#[ignore = "独占机器，Release 运行，输出目录由 XGC_RIGID_OUT 指定"]
fn measure_rigid_instance_bounds() {
    let dir = std::path::PathBuf::from(std::env::var_os("XGC_RIGID_OUT").unwrap());
    fs::create_dir(&dir).unwrap();
    for threads in [1, 8] {
        for offset in [false, true] {
            run(&dir, threads, offset);
        }
    }
}
