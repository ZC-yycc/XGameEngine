//! 真实原生文件、可取消的后台装配与固定步交界。故障注入不使用休眠来猜测工作线程的时序。
#[path = "cells/activation.rs"]
mod activation;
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
        self.file_at(cell, first, 8.)
    }
    fn file_at(&self, cell: WorldCell, first: u64, x: f32) -> CellFile {
        let mut w = World::new();
        w.reserve_entity_ids(first);
        let pose = Transform {
            position: [x, -0.5, 4.],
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
            path: path.file_name().unwrap().to_str().unwrap().into(),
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

#[test]
fn material_hints_follow_only_the_ready_request() {
    use xgc_host::cells::CellCatalog;
    use xgc_world::{Material, StreamingSource};
    let map = Map::new("materials");
    let cells = [
        WorldCell::ZERO,
        WorldCell { x: 1, z: 0 },
        WorldCell { x: 2, z: 0 },
    ];
    let mut files = vec![map.file(cells[0], 10)];
    for (cell, first, name) in [(cells[1], 20, "A.mat"), (cells[2], 30, "B.mat")] {
        let mut w = World::new();
        w.reserve_entity_ids(first);
        for _ in 0..2 {
            w.spawn((
                Transform::default(),
                Material {
                    asset: name.into(),
                    ..Default::default()
                },
            ));
        }
        let path = format!("{}.json", cell.x);
        let bytes = xgc_store::save_world_with_bytes(&map.0.join(&path), &w.world_data()).unwrap();
        files.push(CellFile {
            cell,
            path,
            first: EntityId::from_raw(first),
            count: 2,
            bytes: bytes.len() as u64,
            digest: xgc_asset::content_digest(&bytes),
        });
    }
    let catalog = CellCatalog {
        materials: vec!["A.mat".into(), "B.mat".into()],
        limits: LIMIT,
        radius: 0,
        files,
    };
    fs::write(
        map.0.join("test.xgcells"),
        serde_json::to_vec(&catalog).unwrap(),
    )
    .unwrap();
    let mut world = World::new();
    world.spawn((
        Transform::default(),
        StreamingSource {
            catalog: "test.xgcells".into(),
        },
    ));
    let mut runner = ScriptedRunner::with_assets(world, asset_paths(Some(&map.0), &[])).0;
    runner.prepare_streaming().unwrap();
    assert!(runner.upcoming_cell_materials().is_none());
    for (cell, name) in [(cells[1], "A.mat"), (cells[2], "B.mat")] {
        runner.cell_stream().unwrap().request(cell, [cell]).unwrap();
        assert!(runner.upcoming_cell_materials().is_none());
        runner.cell_stream().unwrap().wait_ready().unwrap();
        let hint = runner.upcoming_cell_materials().unwrap();
        assert_eq!(hint.as_ref(), [name]);
        assert!(std::sync::Arc::ptr_eq(
            hint,
            runner.upcoming_cell_materials().unwrap()
        ));
        assert_eq!(runner.world().origin(), cells[0]);
    }
    assert!(runner.try_commit_cells().unwrap());
    assert!(runner.upcoming_cell_materials().is_none());
    // 进度删去最后一个使用该材质的实体，预热提示仍须反映校验过的源文件。
    let ids = [30, 31].map(EntityId::from_raw);
    runner
        .apply_commands(
            ids.map(|entity| xgc_world::Command::Despawn { entity })
                .into(),
        )
        .unwrap();
    for cell in [cells[1], cells[2]] {
        runner.cell_stream().unwrap().request(cell, [cell]).unwrap();
        runner.cell_stream().unwrap().wait_ready().unwrap();
        if cell == cells[2] {
            assert_eq!(
                runner.upcoming_cell_materials().unwrap().as_ref(),
                ["B.mat"]
            );
        }
        assert!(runner.try_commit_cells().unwrap());
    }
    assert!(ids.iter().all(|&id| runner.world().key(id).is_none()));
}

#[test]
fn scene_transition_checks_the_new_neighborhood_before_retiring_the_old_one() {
    use xgc_base::scene_catalog::SceneCatalog;
    use xgc_host::cells::CellCatalog;
    use xgc_world::{Script, StreamingSource};
    let map = Map::new("scene");
    let a = WorldCell::ZERO;
    let b = WorldCell { x: 1, z: 0 };
    let c = WorldCell { x: 2, z: 0 };
    let declare = |path: &str, files| {
        let catalog = CellCatalog {
            materials: vec![],
            limits: LIMIT,
            radius: 0,
            files,
        };
        fs::write(map.0.join(path), serde_json::to_vec(&catalog).unwrap()).unwrap();
    };
    declare("A.xgcells", vec![map.file(a, 10), map.file(b, 20)]);
    let summit = map.file(c, 30);
    let path = map.0.join(&summit.path);
    declare("C.xgcells", vec![summit]);
    fs::write(
        map.0.join("switch.lua"),
        r#"
        local step=0
        function update(ctx)
            step=step+1
            if step==1 then set_pos(ctx,110,0,8)
            else load_scene(ctx,"Scenes/C.json") end
        end
    "#,
    )
    .unwrap();
    let mut source = World::new();
    source.spawn((
        Transform {
            position: [8., 0., 8.],
            ..Default::default()
        },
        StreamingSource {
            catalog: "A.xgcells".into(),
        },
        Script {
            paths: vec!["switch.lua".into()],
        },
    ));
    let mut destination = World::new();
    destination.reserve_entity_ids(1);
    destination.spawn((
        Transform {
            position: [264., 0., 8.],
            ..Default::default()
        },
        StreamingSource {
            catalog: "C.xgcells".into(),
        },
    ));
    let mut runner = ScriptedRunner::with_assets(source, asset_paths(Some(&map.0), &[])).0;
    runner.set_scene_source(
        SceneCatalog::from_world_paths("Scenes/A.json", ["Scenes/A.json", "Scenes/C.json"]),
        "Scenes/A.json".into(),
        100,
        move |_| Ok(destination.world_data()),
    );
    runner.step().unwrap();
    assert_eq!(runner.cell_stream().unwrap().stats().jobs, 2);
    assert_eq!(ray(runner.world(), 8.), Some(10));
    let original = fs::read(&path).unwrap();
    fs::write(&path, b"broken").unwrap();
    runner.step().unwrap();
    assert_eq!(runner.scene_generation(), 0);
    assert_eq!(runner.world().origin(), a);
    assert_eq!(ray(runner.world(), 8.), Some(10));
    assert_eq!(
        runner.cell_stream().unwrap().resident().collect::<Vec<_>>(),
        [a]
    );
    fs::write(path, original).unwrap();
    runner.step().unwrap();
    assert_eq!(runner.scene_generation(), 1);
    assert_eq!(runner.world().origin(), c);
    assert_eq!(ray(runner.world(), 8.), Some(30));
    assert_eq!(
        runner.cell_stream().unwrap().resident().collect::<Vec<_>>(),
        [c]
    );
    assert!(runner.world().key(EntityId::from_raw(10)).is_none());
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
fn retained_fractional_root_returns_to_source_without_overwriting_gameplay() {
    let map = Map::new("fraction");
    let mut sim = Simulation::new(World::new_in_cell(A));
    let mut stream = CellStream::new(
        &asset_paths(Some(&map.0), &[]),
        sim.world_mut(),
        [map.file(A, 1), map.file_at(B, 3, 6.6)],
        LIMIT,
    )
    .unwrap();
    let center = |stream: &mut CellStream, sim: &mut Simulation, cell| {
        stream.request(cell, [A, B]).unwrap();
        stream.wait_ready().unwrap();
        stream.try_commit(sim).unwrap().unwrap();
    };
    center(&mut stream, &mut sim, A);
    let root = sim.world().key(EntityId::from_raw(3)).unwrap();
    let child = sim.world().key(EntityId::from_raw(4)).unwrap();
    for _ in 0..3 {
        center(&mut stream, &mut sim, B);
        let w = sim.world();
        assert_eq!(w.get::<Transform>(root).unwrap().position[0], 6.6);
        assert_eq!(
            w.get::<GlobalTransform>(child).unwrap().position[0],
            6.6 + 0.5
        );
        assert_eq!(ray(w, 6.6), Some(3));
        assert!(stream.saved_progress().changed.is_empty());
        center(&mut stream, &mut sim, A);
    }
    sim.world_mut().get_mut::<Transform>(root).unwrap().position[0] = 128. + 19.25;
    center(&mut stream, &mut sim, B);
    assert_eq!(
        sim.world().get::<Transform>(root).unwrap().position[0],
        19.25
    );
    assert!(!stream.saved_progress().changed.is_empty());
}

#[test]
fn revisit_keeps_changed_pose() {
    let map = Map::new("pose");
    let mut sim = Simulation::new(World::new_in_cell(A));
    let mut stream = CellStream::new(
        &asset_paths(Some(&map.0), &[]),
        sim.world_mut(),
        [map.file(A, 1), map.file(B, 3)],
        LIMIT,
    )
    .unwrap();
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
    let mut stream = CellStream::new(
        &asset_paths(Some(&map.0), &[]),
        sim.world_mut(),
        [map.file(A, 1), map.file(B, 3)],
        LIMIT,
    )
    .unwrap();
    enter(&mut stream, &mut sim, A);
    let child = EntityId::from_raw(2);
    let key = sim.world().key(child).unwrap();
    assert!(sim.world_mut().despawn(key));
    enter(&mut stream, &mut sim, B);
    enter(&mut stream, &mut sim, A);
    assert_eq!(sim.world().key(child), None);
    assert_eq!(ray(sim.world(), 8.), Some(1));
}

#[test]
fn failed_migration_keeps_the_last_commit_and_allows_a_retry() {
    let map = Map::new("rollback");
    let mut sim = Simulation::new(World::new_in_cell(A));
    let mut stream = CellStream::new(
        &asset_paths(Some(&map.0), &[]),
        sim.world_mut(),
        [map.file(A, 1), map.file(B, 3), map.file(C, 5)],
        CellLimits {
            slots: 2,
            entities: 4,
            ..LIMIT
        },
    )
    .unwrap();
    let key = |sim: &Simulation, id| sim.world().key(EntityId::from_raw(id)).unwrap();
    enter(&mut stream, &mut sim, A);
    let root = key(&sim, 1);
    sim.world_mut().get_mut::<Transform>(root).unwrap().position[0] = 128. + 19.25;
    enter(&mut stream, &mut sim, C);
    let saved = stream.saved_progress();
    assert_eq!(saved.changed.len(), 2);
    assert!(saved.changed.iter().all(|row| row.cell == B));

    // 原文两体能装入，叠加从 A 迁入的父子后才会超预算。C 的当步改动必须留给重试。
    let local = key(&sim, 5);
    let child = key(&sim, 6);
    sim.world_mut()
        .get_mut::<Transform>(local)
        .unwrap()
        .position[0] = -256. + 17.;
    assert!(sim.world_mut().despawn(child));
    stream.request(B, [B]).unwrap();
    stream.wait_ready().unwrap();
    assert!(stream
        .try_commit(&mut sim)
        .unwrap_err()
        .contains("迁移后超出实体预算"));
    assert_eq!(stream.saved_progress(), saved);
    assert_eq!(sim.world().origin(), C);
    assert_eq!(key(&sim, 5), local);
    assert_eq!(
        sim.world().get::<Transform>(local).unwrap().position[0],
        -256. + 17.
    );
    assert!(!sim.world().is_alive(child));

    // 重试前让它留在 C。失败时暂存的迁入记录不能再影响 A。
    sim.world_mut()
        .get_mut::<Transform>(local)
        .unwrap()
        .position[0] = 17.;
    enter(&mut stream, &mut sim, A);
    assert!(sim.world().is_empty());
    enter(&mut stream, &mut sim, B);
    assert_eq!(sim.world().len(), 4);
    assert_eq!(ray(sim.world(), 19.25), Some(1));
    let root = key(&sim, 1);
    sim.world_mut().get_mut::<Transform>(root).unwrap().position[0] = -128. + 8.;
    enter(&mut stream, &mut sim, B);
    assert_eq!(sim.world().len(), 2);
    enter(&mut stream, &mut sim, A);
    assert_eq!(ray(sim.world(), 8.), Some(1));
    assert_eq!(sim.world().len(), 2);
    enter(&mut stream, &mut sim, C);
    assert_eq!(ray(sim.world(), 17.), Some(5));
    assert_eq!(sim.world().len(), 1);
    assert_eq!(stream.saved_progress().removed, [6]);
    enter(&mut stream, &mut sim, B);
    assert_eq!(sim.world().len(), 2);
    assert!(sim.world().key(EntityId::from_raw(1)).is_none());
}

#[test]
fn dormant_arrivals_preserve_the_source_baseline_after_staging() {
    let map = Map::new("dormant");
    let mut sim = Simulation::new(World::new_in_cell(A));
    let mut stream = CellStream::new(
        &asset_paths(Some(&map.0), &[]),
        sim.world_mut(),
        [map.file(A, 1), map.file(B, 3), map.file(C, 5)],
        LIMIT,
    )
    .unwrap();
    let key = |sim: &Simulation, n| sim.world().key(EntityId::from_raw(n)).unwrap();
    enter(&mut stream, &mut sim, A);
    let root = key(&sim, 1);
    let child = key(&sim, 2);
    sim.world_mut().get_mut::<Transform>(root).unwrap().position[0] = 18.25;
    assert!(sim.world_mut().despawn(child));
    enter(&mut stream, &mut sim, B);
    // B 的父子迁入已休眠的 A。回访 A 时，本地行先在后台改写，再与两条迁入行合并。
    let other = key(&sim, 3);
    sim.world_mut()
        .get_mut::<Transform>(other)
        .unwrap()
        .position[0] = -128. + 27.25;
    enter(&mut stream, &mut sim, C);
    enter(&mut stream, &mut sim, A);
    assert_eq!(sim.world().len(), 3);
    assert_eq!(ray(sim.world(), 18.25), Some(1));
    assert_eq!(ray(sim.world(), 27.25), Some(3));
    assert_eq!(
        sim.world()
            .get::<GlobalTransform>(key(&sim, 4))
            .unwrap()
            .position[0],
        27.75
    );
    // 恢复原文应删除进度，不能把上次读到的 18.25 当作新基准。
    let reloaded = key(&sim, 1);
    sim.world_mut()
        .get_mut::<Transform>(reloaded)
        .unwrap()
        .position[0] = 8.;
    enter(&mut stream, &mut sim, C);
    let progress = stream.saved_progress();
    assert_eq!(progress.removed, [2]);
    assert_eq!(
        progress
            .changed
            .iter()
            .map(|c| c.entity.id)
            .collect::<Vec<_>>(),
        [3, 4]
    );
    enter(&mut stream, &mut sim, A);
    assert_eq!(ray(sim.world(), 8.), Some(1));
    assert_eq!(ray(sim.world(), 27.25), Some(3));
}

#[test]
fn prefetched_source_accepts_the_returning_handle_and_the_latest_deletion() {
    let map = Map::new("return");
    let mut sim = Simulation::new(World::new_in_cell(A));
    let mut stream = CellStream::new(
        &asset_paths(Some(&map.0), &[]),
        sim.world_mut(),
        [map.file(A, 1), map.file(B, 3), map.file(C, 5)],
        LIMIT,
    )
    .unwrap();
    enter(&mut stream, &mut sim, A);
    let car = EntityId::from_raw(1);
    let seat = EntityId::from_raw(2);
    let root = sim.world().key(car).unwrap();
    let child = sim.world().key(seat).unwrap();
    sim.world_mut().get_mut::<Transform>(root).unwrap().position[0] = 148.25;
    enter(&mut stream, &mut sim, B);
    assert_eq!(sim.world().len(), 4);
    // 原分区已预取。改写目标但保留该文件，再让车辆在提交前返回，乘客同时离场。
    stream.request(A, [A]).unwrap();
    stream.wait_ready().unwrap();
    stream.request(B, [A, B]).unwrap();
    assert!(stream.poll().unwrap());
    sim.world_mut().get_mut::<Transform>(root).unwrap().position[0] = -128. + 17.25;
    assert!(sim.world_mut().despawn(child));
    stream.try_commit(&mut sim).unwrap().unwrap();
    assert_eq!(sim.world().len(), 3);
    assert_eq!(sim.world().key(car), Some(root));
    assert_eq!(sim.world().key(seat), None);
    assert_eq!(ray(sim.world(), -128. + 17.25), Some(1));
    assert_eq!(stream.saved_progress().removed, [2]);
    assert_eq!(stream.saved_progress().changed[0].cell, A);
    enter(&mut stream, &mut sim, C);
    enter(&mut stream, &mut sim, A);
    assert_eq!(sim.world().len(), 1);
    assert!(!sim.world().is_alive(root));
    assert_eq!(sim.world().key(seat), None);
    assert_eq!(ray(sim.world(), 17.25), Some(1));
    assert_eq!(stream.stats().peak_entities, 6);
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
        &asset_paths(Some(&map.0), &[]),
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
    let path = map.0.join(&bad.path);
    let good = fs::read(&path).unwrap();
    let mut bytes = good.clone();
    bytes[0] = b'[';
    fs::write(&path, bytes).unwrap();
    let mut stream = CellStream::new(
        &asset_paths(Some(&map.0), &[]),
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
    assert!(CellStream::new(
        &asset_paths(Some(&map.0), &[]),
        &mut world,
        [map.file(A, 1), map.file(B, 2)],
        LIMIT
    )
    .is_err());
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
        let mut stream = CellStream::new(
            &asset_paths(Some(&map.0), &[]),
            &mut world,
            [map.file(A, 1)],
            limits,
        )
        .unwrap();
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
    let mut stream = CellStream::new(
        &asset_paths(Some(&map.0), &[]),
        owner.world_mut(),
        [map.file(B, 1)],
        LIMIT,
    )
    .unwrap();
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
        let mut stream = CellStream::new(
            &asset_paths(Some(&map.0), &[]),
            sim.world_mut(),
            [map.file(B, 1)],
            LIMIT,
        )
        .unwrap();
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
    let mut stream = CellStream::new(
        &asset_paths(Some(&map.0), &[]),
        sim.world_mut(),
        [map.file(A, 1), map.file(B, 3)],
        LIMIT,
    )
    .unwrap();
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
