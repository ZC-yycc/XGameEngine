//! 山路分区基准。每进程从相同静态文件起步，单独回读画面，不把回读阻塞计入 CPU 对照。
#[path = "cell_route/fixture.rs"]
mod fixture;
#[path = "cell_route/history.rs"]
mod history;
#[path = "cell_route/motion.rs"]
mod motion;
use fixture::{Entry, COUNT, HOME};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;
use xgc_base::EntityId;
use xgc_host::cells::{CellFile, CellLimits, CellStream};
use xgc_render::{GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage};
use xgc_sim::Simulation;
use xgc_world::{Camera, GlobalTransform, RaycastQuery, Transform, World, WorldCell};

fn ns(start: Instant) -> u64 {
    start.elapsed().as_nanos() as u64
}

fn cell([x, z]: [i32; 2]) -> WorldCell {
    WorldCell {
        x: HOME.x + x / 128,
        z: HOME.z + z / 128,
    }
}

fn near(here: WorldCell) -> BTreeSet<WorldCell> {
    let mut cells = BTreeSet::new();
    for x in here.x - 1..=here.x + 1 {
        for z in here.z - 1..=here.z + 1 {
            cells.insert(WorldCell { x, z });
        }
    }
    cells
}

fn prepare(
    root: &Path,
    entries: &[Entry],
    first: WorldCell,
    extra: usize,
) -> (Simulation, CellStream, xgc_base::EntityKey) {
    let mut world = World::new_in_cell(first);
    let camera = world.spawn((
        Transform {
            rotation: [
                -std::f32::consts::FRAC_1_SQRT_2,
                0.,
                0.,
                std::f32::consts::FRAC_1_SQRT_2,
            ],
            ..Default::default()
        },
        GlobalTransform::default(),
        Camera::default(),
    ));
    let files = entries.iter().map(|e| CellFile {
        cell: e.cell,
        first: EntityId::from_raw(e.first),
        count: COUNT as usize,
        path: e.file.to_str().unwrap().replace('\\', "/"),
        bytes: e.bytes,
        digest: e.digest.clone(),
    });
    let stream = CellStream::new(
        &xgc_asset::AssetPaths::new(root, Default::default(), None),
        &mut world,
        files,
        CellLimits {
            workers: 3,
            slots: 12,
            source_bytes: 1_500_000,
            entities: 12 * COUNT as usize + extra,
        },
    )
    .unwrap();
    (Simulation::new(world), stream, camera)
}

fn main() {
    let args = std::env::args().collect::<Vec<_>>();
    let root = Path::new(&args[1]);
    if args[2] == "make" {
        fixture::make(root, 0.);
        return;
    }
    if args[2] == "motion" {
        motion::check(root);
        return;
    }
    let visual = matches!(args[2].as_str(), "images" | "return-images");
    let returning = matches!(args[2].as_str(), "return" | "return-images");
    let paced = matches!(args[2].as_str(), "paced" | "drive" | "return");
    assert!(paced || visual || args[2] == "cpu");
    let gpu = visual.then(|| GpuContext::headless().unwrap());
    let target = gpu.as_ref().map(|gpu| {
        gpu.create_resource(&ResourceDesc::texture2d(
            "route",
            "rgba8unorm",
            320,
            180,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap()
    });
    let mut renderer = Renderer::new(MeshCache::new(root));
    let mut images = Vec::new();
    let manifest = std::fs::read(root.join("fixture.json")).unwrap();
    let entries: Vec<Entry> = serde_json::from_slice(&manifest).unwrap();
    let index = entries
        .iter()
        .map(|r| (r.cell, r))
        .collect::<BTreeMap<_, _>>();
    let edits = args.get(3).map(|s| s.parse::<usize>().unwrap());
    assert!(edits.is_none() || args[2] != "paced");
    assert!(!returning || edits.is_some());
    let mut steps = if returning {
        // 进入第三区，卸载源区，折返时再激活。与长路线保持相同步长和预取提前量。
        (192..=448)
            .chain((192..448).rev())
            .map(|x| [x, 192])
            .collect()
    } else if edits.is_some() {
        history::route()
    } else {
        fixture::route()
    };
    if args[2] == "paced" {
        steps.truncate(321);
    }
    let (mut sim, mut stream, camera) =
        prepare(root, &entries, cell(steps[0]), usize::from(edits.is_some()));
    let mut drive = edits.map(|n| history::Drive::seed(n, &entries, &mut sim, &mut stream));
    let mut targets = steps.iter().map(|p| cell(*p)).collect::<Vec<_>>();
    targets.dedup();
    let mut targets = targets.into_iter();
    let first = targets.next().unwrap();
    let mut live = BTreeSet::new();
    let mut late = 0;
    let mut frames = Vec::new();
    let mut events = Vec::new();
    let mut commits = Vec::new();
    let mut host = Vec::new();
    let mut polls = vec![0u64; steps.len()];
    let mut hits = 0;
    let mut visited = BTreeSet::new();
    let mut starts = Vec::new();
    let start = Instant::now();
    for (frame, &p) in steps.iter().enumerate() {
        // 节拍试验保留每次实际起步时间，不补删帧。休眠在计时区间之外。
        if paced {
            let target = start + std::time::Duration::from_secs_f64(frame as f64 / 60.);
            std::thread::sleep(target.saturating_duration_since(Instant::now()));
            starts.push(ns(start));
        }
        let begin = Instant::now();
        if let Some(d) = &mut drive {
            if frame != 0 {
                d.drive(sim.world_mut(), p[0]);
            }
        }
        let here = cell(p);
        let changed = frame == 0 || here != sim.world().origin();
        if frame == 0 {
            stream.request(first, near(first)).unwrap();
        }
        if changed {
            let wanted = near(here);
            let bytes: u64 = wanted
                .difference(&live)
                .map(|added| index[added].bytes)
                .sum();
            visited.extend(wanted.iter().copied());
            if !stream.poll().unwrap() {
                if frame > 0 {
                    late += 1;
                }
                stream.wait_ready().unwrap();
            }
            let ready = ns(begin);
            let before = stream.stats();
            let commit = Instant::now();
            stream.try_commit(&mut sim).unwrap().expect("一整批就绪");
            let cost = ns(commit);
            let after = stream.stats();
            host.push([
                after.capture_ns - before.capture_ns,
                after.overlay_ns - before.overlay_ns,
                after.align_ns - before.align_ns,
                after.activate_ns - before.activate_ns,
            ]);
            commits.push(stream.last_commit().unwrap());
            assert_eq!(stream.resident().collect::<BTreeSet<_>>(), wanted);
            live = wanted;
            events.push((frame, here.x, here.z, bytes, ready, cost));
            // 已知路线，完成本次切换后立即发出下一组。
            if let Some(next) = targets.next() {
                stream.request(next, near(next)).unwrap();
            }
        } else {
            let poll = Instant::now();
            stream.poll().unwrap();
            polls[frame] = ns(poll);
        }
        if frame == 0 {
            if let Some(d) = &mut drive {
                d.drive(sim.world_mut(), p[0]);
            }
        }
        let point = [(p[0] % 128) as f32 + 0.25, 52., (p[1] % 128) as f32 + 0.25];
        sim.world_mut()
            .get_mut::<Transform>(camera)
            .unwrap()
            .position = point;
        sim.advance_with(vec![], |_| {}).unwrap();
        let w = sim.world();
        let hit = w
            .raycast(&RaycastQuery {
                origin: point,
                direction: [0., -1., 0.],
                max_distance: 64.,
                exclude_entity: None,
                layer_mask: None,
            })
            .unwrap_or_else(|| panic!("路面空洞 {frame} {p:?}"));
        let elapsed = ns(begin);
        assert_eq!(
            hit.entity,
            Some(EntityId::from_raw(index[&here].first)),
            "第 {frame} 步"
        );
        assert!((hit.distance - 52.).abs() < 0.001);
        let extra = drive.as_ref().map_or(0, |d| d.check(w, point, &live));
        assert_eq!(w.len(), (9 * COUNT + 1) as usize + extra);
        frames.push(elapsed);
        hits += 1;
        if changed {
            for location in near(here) {
                let first = index[&location].first;
                for raw in first..first + COUNT {
                    assert!(w.key(EntityId::from_raw(raw)).is_some());
                }
            }
        }
        if let (Some(gpu), Some(texture)) = (&gpu, &target) {
            // 折返按同一世界位置配对。单元边界两侧各保留多帧，检查源区卸载与重新装入。
            let sample = if returning {
                matches!(frame, 0 | 188..=196 | 316..=324 | 512)
            } else {
                [0, 63, 64, 65, 1664, 2112, 6272, 9984].contains(&frame)
            };
            if sample {
                let texture = texture.as_texture().unwrap();
                let stats = renderer.render(gpu, texture, w).unwrap();
                assert_eq!(stats.directional_shadow_passes, 4);
                let pixels = gpu.read_texture_rgba8(texture, 320, 180).unwrap();
                assert!(pixels.chunks_exact(4).any(|pixel| pixel != &pixels[..4]));
                images.push((
                    frame,
                    stats.draw_calls,
                    stats.directional_shadow_draw_calls,
                    xgc_asset::content_digest(&pixels),
                ));
            }
        }
    }
    let mut report = json!({"stream":stream.stats(),"late":late,"starts":starts,"commits":commits,"host":host,"polls":polls,
        "source":xgc_asset::content_digest(&manifest),"hits":hits,"visited":visited.len(),
        "frames":frames,"events":events,"images":images,"world":sim.world().state_hash()});
    if let Some(d) = drive {
        report["history"] = d.verify(&mut stream, &mut sim);
    }
    println!("{report}");
}
