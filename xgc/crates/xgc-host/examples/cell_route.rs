//! 山路分区基准。每进程从相同静态文件起步，单独回读画面，不把回读阻塞计入 CPU 对照。
#[path = "cell_route/fixture.rs"]
mod fixture;
use fixture::{Entry, COUNT, HOME};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;
use xgc_base::EntityId;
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

fn main() {
    let args = std::env::args().collect::<Vec<_>>();
    let root = Path::new(&args[1]);
    if args[2] == "make" {
        fixture::make(root);
        return;
    }
    let visual = args[2] == "images";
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
    let steps = fixture::route();
    let mut world = World::new_in_cell(cell(steps[0]));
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
    world.reserve_entity_ids(COUNT * entries.len() as u64);
    let mut sim = Simulation::new(world);
    let mut live = BTreeSet::new();
    let mut frames = Vec::new();
    let mut events = Vec::new();
    let mut hits = 0;
    let mut visited = BTreeSet::new();
    for (frame, &p) in steps.iter().enumerate() {
        let begin = Instant::now();
        let here = cell(p);
        let changed = frame == 0 || here != sim.world().origin();
        if changed {
            let wanted = near(here);
            let mut staging = Vec::new();
            let mut bytes = 0;
            for added in wanted.difference(&live) {
                let entry = index[added];
                let buf = std::fs::read(root.join(&entry.file)).unwrap();
                assert_eq!(entry.bytes, buf.len() as u64);
                assert_eq!(entry.digest, xgc_asset::content_digest(&buf));
                bytes += entry.bytes;
                let data = xgc_store::decode_world_json(&buf).unwrap();
                assert_eq!(data.entities.len(), COUNT as usize);
                for row in data.entities {
                    let snapshot = sim.world().snapshot_from_data(&row).unwrap();
                    staging.push((*added, snapshot));
                }
                visited.insert(*added);
            }
            let ready = ns(begin);
            let commit = Instant::now();
            sim.rebase(here);
            let world = sim.world_mut();
            for old in live.difference(&wanted) {
                let first = index[old].first;
                for n in first..first + COUNT {
                    let key = world.key(EntityId::from_raw(n)).unwrap();
                    assert!(world.despawn(key));
                }
            }
            for (added, snapshot) in staging {
                let shift = added.relative_to(here);
                let id = world.restore_entity(snapshot).unwrap();
                let key = world.key(id).unwrap();
                for axis in [0, 2] {
                    world.get_mut::<Transform>(key).unwrap().position[axis] += shift[axis] as f32;
                    world.get_mut::<GlobalTransform>(key).unwrap().position[axis] +=
                        shift[axis] as f32;
                }
            }
            live = wanted;
            let cost = ns(commit);
            events.push((frame, here.x, here.z, bytes, ready, cost));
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
        assert_eq!(w.len(), (9 * COUNT + 1) as usize);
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
            if [0, 63, 64, 65, 1664, 2112, 6272, 9984].contains(&frame) {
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
    println!(
        "{}",
        json!({"source":xgc_asset::content_digest(&manifest),"hits":hits,"visited":visited.len(),"frames":frames,"events":events,"images":images,"world":sim.world().state_hash()})
    );
}
