//! 真实原生文件、可取消的后台装配与固定步交界。故障注入不使用休眠来猜测工作线程的时序。
#[path = "cells/persistence.rs"]
mod persistence;
use std::{fs, path::PathBuf};
use xgc_base::EntityId;
use xgc_host::{
    asset_paths,
    cells::{CellFile, CellLimits, CellStream},
    ScriptedRunner,
};
use xgc_sim::Simulation;
use xgc_world::{GlobalTransform, Parent, PhysicsBody, RaycastQuery, Transform, World, WorldCell};

const A: WorldCell = WorldCell { x: 781, z: -782 };
const B: WorldCell = WorldCell { x: 782, z: -782 };
const C: WorldCell = WorldCell { x: 783, z: -782 };
const LIMIT: CellLimits = CellLimits {
    workers: 1,
    slots: 3,
    source_bytes: 100000,
    entities: 6,
};

struct Map(PathBuf);
impl Map {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "xgc-cells-{name}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn file(&self, cell: WorldCell, first: u64) -> CellFile {
        let mut w = World::new();
        w.reserve_entity_ids(first);
        let pose = Transform {
            position: [8., -0.5, 4.],
            ..Default::default()
        };
        let key = w.spawn((
            pose,
            GlobalTransform::from_local(&pose),
            PhysicsBody {
                kind: "static".into(),
                shape: "cuboid".into(),
                half_extents: [2., 0.5, 2.],
                ..Default::default()
            },
        ));
        let local = Transform {
            position: [0.5, 2., 0.],
            ..Default::default()
        };
        w.spawn((
            local,
            GlobalTransform::default(),
            Parent {
                entity: w.entity(key).unwrap(),
            },
        ));
        let path = self.0.join(format!("{}.json", cell.x));
        let bytes = xgc_store::save_world_with_bytes(&path, &w.world_data()).unwrap();
        CellFile {
            cell,
            path,
            first: EntityId::from_raw(first),
            count: 2,
            bytes: bytes.len() as u64,
            digest: xgc_asset::content_digest(&bytes),
        }
    }
}
impl Drop for Map {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ray(w: &World, x: f32) -> Option<u64> {
    w.raycast(&RaycastQuery {
        origin: [x, 5., 4.],
        direction: [0., -1., 0.],
        max_distance: 8.,
        layer_mask: None,
        exclude_entity: None,
    })
    .and_then(|hit| hit.entity.map(EntityId::raw))
}

#[test]
fn revisit_keeps_changed_pose() {
    let map = Map::new("pose");
    let mut sim = Simulation::new(World::new_in_cell(A));
    let mut stream =
        CellStream::new(sim.world_mut(), [map.file(A, 1), map.file(B, 3)], LIMIT).unwrap();
    enter(&mut stream, &mut sim, A);
    let first = EntityId::from_raw(1);
    let key = sim.world().key(first).unwrap();
    sim.world_mut().get_mut::<Transform>(key).unwrap().position[0] = 18.;
    enter(&mut stream, &mut sim, B);
    enter(&mut stream, &mut sim, A);
    assert!(!sim.world().is_alive(key));
    assert_eq!(ray(sim.world(), 18.), Some(1));
    assert_eq!(ray(sim.world(), 8.), None);
}

#[test]
fn revisit_keeps_deleted_child_absent() {
    let map = Map::new("removed");
    let mut sim = Simulation::new(World::new_in_cell(A));
    let mut stream =
        CellStream::new(sim.world_mut(), [map.file(A, 1), map.file(B, 3)], LIMIT).unwrap();
    enter(&mut stream, &mut sim, A);
    let child = EntityId::from_raw(2);
    let key = sim.world().key(child).unwrap();
    assert!(sim.world_mut().despawn(key));
    enter(&mut stream, &mut sim, B);
    enter(&mut stream, &mut sim, A);
    assert_eq!(sim.world().key(child), None);
    assert_eq!(ray(sim.world(), 8.), Some(1));
}

fn enter(stream: &mut CellStream, sim: &mut Simulation, target: WorldCell) {
    stream.request(target, [target]).unwrap();
    stream.wait_ready().unwrap();
    assert!(stream.try_commit(sim).unwrap().is_some());
}

#[test]
fn script_host_switches_without_advancing_physics_or_reusing_handles() {
    let map = Map::new("resident");
    let mut world = World::new_in_cell(A);
    world.spawn((Transform::default(), GlobalTransform::default()));
    let mut runner = ScriptedRunner::with_assets(world, asset_paths(Some(&map.0), &[])).0;
    runner
        .open_cells([map.file(A, 1), map.file(B, 3)], LIMIT)
        .unwrap();
    assert_eq!(runner.world().next_entity_id().raw(), 5);
    let mut old = None;
    for _ in 0..100 {
        for (cell, first) in [(A, 1), (B, 3)] {
            let stream = runner.cell_stream().unwrap();
            stream.request(cell, [cell]).unwrap();
            stream.wait_ready().unwrap();
            assert!(runner.try_commit_cells().unwrap());
            assert!(!runner.try_commit_cells().unwrap());
            assert_eq!(runner.world().origin(), cell);
            if let Some(key) = old {
                assert!(!runner.world().is_alive(key));
            }
            old = runner.world().key(EntityId::from_raw(first));
            assert_eq!(runner.world().len(), 3);
            assert_eq!(ray(runner.world(), 8.), Some(first));
            assert_eq!(
                ray(runner.world(), if cell == B { -120. } else { 136. }),
                None
            );
            runner.step().unwrap();
            let w = runner.world();
            let child = w.key(EntityId::from_raw(first + 1)).unwrap();
            assert_eq!(w.get::<Transform>(child).unwrap().position, [0.5, 2., 0.]);
            assert_eq!(
                w.get::<GlobalTransform>(child).unwrap().position,
                [8.5, 1.5, 4.]
            );
            assert_eq!(ray(w, 8.), Some(first));
        }
    }
    let stats = runner.cell_stream().unwrap().stats();
    assert_eq!(
        (stats.activated, stats.unloaded, stats.peak_slots),
        (200, 199, 2)
    );
}

#[test]
fn canceled_late_result_cannot_satisfy_reentry() {
    let map = Map::new("cancel");
    let mut sim = Simulation::new(World::new_in_cell(A));
    let mut stream = CellStream::new(
        sim.world_mut(),
        [map.file(A, 1), map.file(B, 3)],
        CellLimits { slots: 1, ..LIMIT },
    )
    .unwrap();
    stream.request(A, [A]).unwrap();
    stream.request(B, [B]).unwrap();
    stream.request(A, [A]).unwrap();
    stream.wait_ready().unwrap();
    let stats = stream.stats();
    assert_eq!(
        (stats.jobs, stats.canceled, stats.stale, stats.peak_slots),
        (2, 1, 1, 1)
    );
    assert_eq!(stream.pending(), 0);
    assert!(sim.world().is_empty());
    stream.try_commit(&mut sim).unwrap().unwrap();
    assert_eq!(ray(sim.world(), 8.), Some(1));
    assert!(stream.request(B, [B]).is_err());
    assert_eq!(stream.resident().collect::<Vec<_>>(), [A]);
}

#[test]
fn corrupt_file_keeps_the_entire_previous_set_and_retry_reuses_valid_rows() {
    let map = Map::new("retry");
    let mut sim = Simulation::new(World::new_in_cell(A));
    let bad = map.file(C, 5);
    let path = bad.path.clone();
    let good = fs::read(&path).unwrap();
    let mut bytes = good.clone();
    bytes[0] = b'[';
    fs::write(&path, bytes).unwrap();
    let mut stream = CellStream::new(
        sim.world_mut(),
        [map.file(A, 1), map.file(B, 3), bad],
        LIMIT,
    )
    .unwrap();
    stream.request(A, [A]).unwrap();
    stream.wait_ready().unwrap();
    stream.try_commit(&mut sim).unwrap().unwrap();
    let before = sim.world().state_hash();
    stream.request(B, [B, C]).unwrap();
    assert!(stream.wait_ready().unwrap_err().contains("摘要"));
    assert!(stream.try_commit(&mut sim).is_err());
    assert_eq!(sim.world().state_hash(), before);
    assert_eq!(ray(sim.world(), 8.), Some(1));
    assert_eq!(sim.world().origin(), A);
    fs::write(path, good).unwrap();
    stream.request(B, [B, C]).unwrap();
    stream.wait_ready().unwrap();
    stream.try_commit(&mut sim).unwrap().unwrap();
    assert_eq!(stream.stats().jobs, 4);
    assert_eq!(stream.stats().failures, 1);
    assert_eq!(ray(sim.world(), 8.), Some(3));
    assert_eq!(ray(sim.world(), 136.), Some(5));
    assert_eq!(ray(sim.world(), -120.), None);
    sim.advance_with(Vec::new(), |_| {}).unwrap();
    let child = sim.world().key(EntityId::from_raw(6)).unwrap();
    assert_eq!(
        sim.world().get::<GlobalTransform>(child).unwrap().position,
        [136.5, 1.5, 4.]
    );
}

#[test]
fn invalid_catalog_and_budget_never_evict_anything() {
    let map = Map::new("index");
    let mut world = World::new();
    assert!(CellStream::new(&mut world, [map.file(A, 1), map.file(B, 2)], LIMIT).is_err());
    assert_eq!(world.next_entity_id().raw(), 0);
    for limits in [
        CellLimits {
            source_bytes: 1,
            ..LIMIT
        },
        CellLimits {
            entities: 1,
            ..LIMIT
        },
    ] {
        let mut stream = CellStream::new(&mut world, [map.file(A, 1)], limits).unwrap();
        assert!(stream.request(A, [A]).is_err());
        assert!(stream.request(C, [C]).is_err());
        assert_eq!(stream.stats().jobs, 0);
    }
}

#[test]
fn foreign_simulation_cannot_consume_a_prepared_request() {
    let map = Map::new("owner");
    let mut owner = Simulation::new(World::new_in_cell(A));
    let mut foreign = Simulation::new(World::new_in_cell(A));
    let mut stream = CellStream::new(owner.world_mut(), [map.file(B, 1)], LIMIT).unwrap();
    stream.request(B, [B]).unwrap();
    stream.wait_ready().unwrap();
    let before = foreign.world().state_hash();
    assert!(stream.try_commit(&mut foreign).is_err());
    assert_eq!(foreign.world().state_hash(), before);
    assert_eq!(foreign.world().origin(), A);
    stream.try_commit(&mut owner).unwrap().unwrap();
    assert_eq!(ray(owner.world(), 8.), Some(1));
}

#[test]
fn replacing_world_contents_invalidates_pending_work_only_on_success() {
    let map = Map::new("replacement");
    for snapshot in [false, true] {
        let mut sim = Simulation::new(World::new_in_cell(A));
        let mut stream = CellStream::new(sim.world_mut(), [map.file(B, 1)], LIMIT).unwrap();
        stream.request(B, [B]).unwrap();
        stream.wait_ready().unwrap();
        let replacement = World::new_in_cell(A);
        let w = sim.world_mut();
        let previous = w.instance();
        assert!(w
            .restore_world_from(0, |_| Err("读取失败".into()), |_| {})
            .is_err());
        assert!(previous.matches(w));
        if snapshot {
            w.restore_snapshot(&replacement.snapshot()).unwrap();
        } else {
            w.restore_world_data(&replacement.world_data()).unwrap();
        }
        let before = sim.world().state_hash();
        assert!(stream.try_commit(&mut sim).is_err());
        assert_eq!(sim.world().state_hash(), before);
    }
}

#[test]
fn invalid_parent_chain_is_rejected_before_publication() {
    for parent in [2, 7] {
        let mut source = World::new();
        source.reserve_entity_ids(1);
        for raw in [parent, 1] {
            source.spawn((
                Transform::default(),
                GlobalTransform::default(),
                Parent {
                    entity: EntityId::from_raw(raw),
                },
            ));
        }
        let receiver = World::new_in_cell(A);
        assert!(receiver.prepare_cell(B, source.world_data()).is_err());
        assert!(receiver.is_empty());
    }
}

#[test]
fn stale_keys_and_identity_conflicts_reject_the_whole_transaction() {
    let map = Map::new("generation");
    let mut sim = Simulation::new(World::new_in_cell(A));
    let mut stream =
        CellStream::new(sim.world_mut(), [map.file(A, 1), map.file(B, 3)], LIMIT).unwrap();
    stream.request(A, [A]).unwrap();
    stream.wait_ready().unwrap();
    stream.try_commit(&mut sim).unwrap().unwrap();
    let w = sim.world_mut();
    let id = EntityId::from_raw(1);
    let old = w.key(id).unwrap();
    let backup = w.snapshot_from_data(&w.entity_data(id).unwrap()).unwrap();
    w.restore_entity(backup.clone().with_id(EntityId::from_raw(3)))
        .unwrap();
    stream.request(B, [B]).unwrap();
    stream.wait_ready().unwrap();
    let before = sim.world().state_hash();
    assert!(stream.try_commit(&mut sim).is_err());
    assert_eq!(sim.world().state_hash(), before);
    assert_eq!(sim.world().origin(), A);
    let w = sim.world_mut();
    assert!(w.despawn(w.key(EntityId::from_raw(3)).unwrap()));
    assert!(w.despawn(old));
    w.restore_entity(backup).unwrap();
    stream.request(B, [B]).unwrap();
    stream.wait_ready().unwrap();
    let before = sim.world().state_hash();
    assert!(stream.try_commit(&mut sim).is_err());
    assert_eq!(sim.world().state_hash(), before);
    assert_ne!(sim.world().key(id), Some(old));
}
