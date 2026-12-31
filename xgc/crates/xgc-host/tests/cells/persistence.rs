//! 通过脚本的帧末存读档验证。子进程只得到资产根目录和自己的新会话。
use super::*;
use xgc_reflect::{Component, Value};
use xgc_world::{Command, SaveValue, Script};

fn travel(runner: &mut ScriptedRunner, cell: WorldCell, wanted: &[WorldCell]) {
    let stream = runner.cell_stream().unwrap();
    stream.request(cell, wanted.iter().copied()).unwrap();
    stream.wait_ready().unwrap();
    assert!(runner.try_commit_cells().unwrap());
}

fn profile(root: &std::path::Path) -> xgc_store::UserData {
    xgc_store::UserData::at(
        root,
        xgc_store::DataScope::Preview,
        &"ab1234567890abcdeffedcba09876543".parse().unwrap(),
    )
}

fn host(root: &std::path::Path) -> ScriptedRunner {
    let mut w = World::new_in_cell(A);
    w.spawn((
        Transform::default(),
        Script {
            paths: vec!["progress.lua".into()],
        },
    ));
    let mut runner = ScriptedRunner::with_assets(w, asset_paths(Some(root), &[])).0;
    runner.set_user_data(profile(root));
    let files = [(A, 1), (B, 3), (C, 5)].map(|(cell, first)| {
        let path = root.join(format!("{}.json", cell.x));
        let bytes = fs::read(&path).unwrap();
        CellFile {
            cell,
            path: path.file_name().unwrap().to_str().unwrap().into(),
            first: EntityId::from_raw(first),
            count: 2,
            bytes: bytes.len() as u64,
            digest: xgc_asset::content_digest(&bytes),
        }
    });
    runner
        .open_cells(
            files,
            CellLimits {
                slots: 4,
                entities: 10,
                ..LIMIT
            },
        )
        .unwrap();
    runner
}

fn seed(map: &Map) {
    for (cell, first) in [(A, 1), (B, 3), (C, 5)] {
        map.file(cell, first);
    }
    fs::write(
        map.0.join("progress.lua"),
        r#"
        local frame=0
        function update(ctx)
            frame=frame+1
            if frame==1 then
                if has_save(ctx,"journey") then
                    assert(load_game(ctx,"journey")==nil)
                else
                    assert(save_set(ctx,"checkpoint",19))
                    assert(entity_save_set(ctx,1,"fuel",37))
                    assert(save_game(ctx,"journey")==nil)
                end
            elseif frame==2 then
                assert(save_get(ctx,"checkpoint")==19)
                assert(entity_save_get(ctx,1,"fuel")==37)
                assert(save_game(ctx,"revisit")==nil)
            end
        end
    "#,
    )
    .unwrap();
}

fn move_car(runner: &mut ScriptedRunner) {
    runner
        .apply_commands(vec![Command::SetField {
            entity: EntityId::from_raw(1),
            component: Transform::ID,
            field: "position".into(),
            value: Value::Vec3([148.25, -0.5, 4.]),
        }])
        .unwrap();
}

fn write(root: &std::path::Path) {
    let mut r = host(root);
    travel(&mut r, A, &[A, B]);
    let key = r.world().key(EntityId::from_raw(1)).unwrap();
    move_car(&mut r);
    r.apply_commands(vec![Command::Despawn {
        entity: EntityId::from_raw(4),
    }])
    .unwrap();
    travel(&mut r, B, &[B]);
    assert_eq!(r.world().key(EntityId::from_raw(1)), Some(key));
    assert_eq!(
        r.world().get::<Transform>(key).unwrap().position,
        [20.25, -0.5, 4.]
    );
    travel(&mut r, C, &[C]);
    assert!(!r.world().is_alive(key));
    assert_eq!(r.world().len(), 3);
    r.step().unwrap();
    assert_eq!(r.last_save_succeeded(), Some(true));
    let saved = xgc_store::read_save(&profile(root).root().unwrap(), "journey").unwrap();
    assert_eq!(saved.entities.len(), 1);
    assert_eq!(saved.cells.resident, [C]);
    assert_eq!(saved.cells.removed, [4]);
    assert_eq!(saved.cells.changed.len(), 2);
    for row in &saved.cells.changed {
        assert_eq!(row.cell, B);
    }
    assert_eq!(
        saved.cells.changed[0].entity.vars["fuel"],
        SaveValue::Number(37.)
    );
}

fn read(root: &std::path::Path) {
    let mut r = host(root);
    travel(&mut r, A, &[A]);
    let old = r.world().key(EntityId::from_raw(1)).unwrap();
    r.cell_stream().unwrap().request(B, [B]).unwrap();
    r.step().unwrap();
    assert_eq!(
        r.drain_save_errors().collect::<Vec<_>>(),
        Vec::<String>::new()
    );
    assert_eq!(r.world().origin(), C);
    assert_eq!(r.cell_stream().unwrap().resident().collect::<Vec<_>>(), [C]);
    assert!(!r.try_commit_cells().unwrap());
    assert!(!r.world().is_alive(old));
    assert_eq!(ray(r.world(), 8.), Some(5));
    travel(&mut r, B, &[B]);
    assert_eq!(ray(r.world(), 20.25), Some(1));
    let child = r.world().key(EntityId::from_raw(2)).unwrap();
    assert_eq!(
        r.world().get::<GlobalTransform>(child).unwrap().position,
        [20.75, 1.5, 4.]
    );
    assert!(r.world().key(EntityId::from_raw(4)).is_none());
    r.step().unwrap();
    assert_eq!(r.last_save_succeeded(), Some(true));
    let state = xgc_store::read_save(&profile(root).root().unwrap(), "revisit").unwrap();
    assert_eq!(state.cells.removed, [4]);
    assert_eq!(state.cells.changed.len(), 2);
    travel(&mut r, A, &[A, B]);
    assert_eq!(r.world().len(), 4);
    assert_eq!(ray(r.world(), 148.25), Some(1));
    assert_eq!(ray(r.world(), 8.), None);
    travel(&mut r, A, &[A]);
    assert!(r.world().key(EntityId::from_raw(1)).is_none());
    for _ in 0..6 {
        travel(&mut r, C, &[C]);
        travel(&mut r, B, &[B]);
        assert_eq!(ray(r.world(), 20.25), Some(1));
        assert!(r.world().key(EntityId::from_raw(4)).is_none());
    }
}

#[test]
fn broken_slots_and_sources_preserve_the_current_neighbourhood() {
    let map = Map::new("fault");
    seed(&map);
    write(&map.0);
    fs::write(
        map.0.join("progress.lua"),
        "function update(ctx) assert(load_game(ctx,'journey')==nil) end",
    )
    .unwrap();
    let data = profile(&map.0).root().unwrap();
    let slot = xgc_store::save_slot_path(&data, "journey").unwrap();
    let valid = fs::read(&slot).unwrap();
    let original = xgc_store::read_save(&data, "journey").unwrap();
    let mut r = host(&map.0);
    travel(&mut r, B, &[B]);
    let base = r.world().key(EntityId::from_raw(3)).unwrap();
    let check = |r: &mut ScriptedRunner| {
        let bytes = fs::read(&slot).unwrap();
        r.step().unwrap();
        let errors = r.drain_save_errors().collect::<Vec<_>>();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("journey"), "{errors:?}");
        assert_eq!(r.world().origin(), B);
        assert_eq!(r.world().key(EntityId::from_raw(3)), Some(base));
        assert_eq!(ray(r.world(), 8.), Some(3));
        assert_eq!(r.cell_stream().unwrap().resident().collect::<Vec<_>>(), [B]);
        assert_eq!(fs::read(&slot).unwrap(), bytes);
    };
    fs::write(&slot, &valid[..valid.len() / 2]).unwrap();
    check(&mut r);
    let mut missing = original.clone();
    missing.cells.changed.remove(0);
    missing.cells.removed.push(1);
    xgc_store::write_save(&data, "journey", &missing).unwrap();
    check(&mut r);
    let mut duplicate = original.clone();
    duplicate.cells.removed.push(1);
    assert!(xgc_store::write_save(&data, "journey", &duplicate).is_err());
    let mut bad_target = original.clone();
    bad_target.cells.changed[0].entity.position[0] = -0.5;
    xgc_store::write_save(&data, "journey", &bad_target).unwrap();
    check(&mut r);
    let mut stale = original.clone();
    stale.cells.catalog = "0".repeat(64);
    xgc_store::write_save(&data, "journey", &stale).unwrap();
    check(&mut r);
    fs::write(&slot, valid).unwrap();
    // 迁移车的源单元 A 在 C 读档时不驻留，同样必须校验原件。
    let path = map.0.join(format!("{}.json", A.x));
    let source = fs::read(&path).unwrap();
    let mut corrupt = source.clone();
    corrupt[0] = b'[';
    fs::write(&path, corrupt).unwrap();
    check(&mut r);
    fs::write(&path, source).unwrap();
    r.step().unwrap();
    assert_eq!(r.drain_save_errors().count(), 0);
    assert_eq!(r.world().origin(), C);
    assert!(!r.world().is_alive(base));
    let restored = r.world().key(EntityId::from_raw(5)).unwrap();
    r.step().unwrap();
    assert_eq!(r.drain_save_errors().count(), 0);
    assert!(!r.world().is_alive(restored));
    assert_eq!(ray(r.world(), 8.), Some(5));
    travel(&mut r, B, &[B]);
    assert_eq!(ray(r.world(), 20.25), Some(1));
}

#[test]
fn unmodified_cells_do_not_accumulate_progress() {
    let map = Map::new("pristine");
    seed(&map);
    fs::write(
        map.0.join("progress.lua"),
        "function update(ctx) assert(save_game(ctx,'clean')==nil) end",
    )
    .unwrap();
    let mut runner = host(&map.0);
    for cell in [A, B, C, B, C, A] {
        travel(&mut runner, cell, &[cell]);
        runner.step().unwrap();
        assert_eq!(runner.last_save_succeeded(), Some(true));
        let snapshot = xgc_store::read_save(&profile(&map.0).root().unwrap(), "clean").unwrap();
        assert_eq!(snapshot.entities.len(), 1);
        assert_eq!(snapshot.cells.resident, [cell]);
        assert!(snapshot.cells.removed.is_empty() && snapshot.cells.changed.is_empty());
    }
}

#[test]
fn moving_family_crosses_into_a_prefetched_cell_without_duplication() {
    let map = Map::new("moving");
    seed(&map);
    let mut r = host(&map.0);
    travel(&mut r, A, &[A]);
    let original = r.world().key(EntityId::from_raw(1)).unwrap();
    r.cell_stream().unwrap().request(B, [B]).unwrap();
    r.cell_stream().unwrap().wait_ready().unwrap();
    move_car(&mut r);
    assert!(r.try_commit_cells().unwrap());
    assert_eq!(r.world().key(EntityId::from_raw(1)), Some(original));
    assert_eq!(ray(r.world(), 20.25), Some(1));
    travel(&mut r, C, &[C]);
    travel(&mut r, B, &[A, B]);
    assert_eq!(r.world().len(), 5);
    assert_eq!(ray(r.world(), 20.25), Some(1));
    assert!(!r.world().is_alive(original));
}

#[test]
fn dynamic_revisit_restores_angular_and_linear_motion_before_the_next_tick() {
    let map = Map::new("motion");
    let mut body = World::new();
    body.reserve_entity_ids(1);
    let pose = Transform {
        position: [8., 1., 4.],
        ..Default::default()
    };
    body.spawn((
        pose,
        GlobalTransform::from_local(&pose),
        xgc_world::Velocity::default(),
        PhysicsBody {
            kind: "dynamic".into(),
            shape: "cuboid".into(),
            half_extents: [0.5; 3],
            ..Default::default()
        },
    ));
    let path = map.0.join("moving.json");
    let bytes = xgc_store::save_world_with_bytes(&path, &body.world_data()).unwrap();
    let first = EntityId::from_raw(1);
    let file = CellFile {
        cell: A,
        path: path.file_name().unwrap().to_str().unwrap().into(),
        first,
        count: 1,
        bytes: bytes.len() as u64,
        digest: xgc_asset::content_digest(&bytes),
    };
    let mut sim = Simulation::new(World::new_in_cell(A));
    let mut stream = CellStream::new(
        &asset_paths(Some(&map.0), &[]),
        sim.world_mut(),
        [file, map.file(B, 3)],
        LIMIT,
    )
    .unwrap();
    enter(&mut stream, &mut sim, A);
    let linear = [0.125, 0.25, 0.5];
    let angular = [0.5, -1., 2.];
    sim.world_mut()
        .queue_body_restore(first, pose, linear, angular);
    sim.restore_body_queries();
    for _ in 0..3 {
        enter(&mut stream, &mut sim, B);
        assert_eq!(ray(sim.world(), 8.), Some(3));
        enter(&mut stream, &mut sim, A);
        let state = sim.world().body_motion(first).unwrap();
        assert_eq!((state.linear, state.angular), (linear, angular));
        assert_eq!(ray(sim.world(), 8.), Some(1));
        let restored = sim.world().key(first).unwrap();
        assert_eq!(
            sim.world()
                .get::<xgc_world::Velocity>(restored)
                .unwrap()
                .linear,
            linear
        );
    }
}

#[test]
fn rebasing_a_fractional_prop_does_not_create_progress() {
    let map = Map::new("fraction");
    let mut a = map.file(A, 1);
    let mut data = xgc_store::decode_world_json(&fs::read(map.0.join(&a.path)).unwrap()).unwrap();
    let root = &mut data.entities[0];
    let transform = root
        .components
        .iter_mut()
        .find(|c| c.component == Transform::ID)
        .unwrap();
    *transform = xgc_world::ComponentData::from_component(&Transform {
        position: [0.1, -0.5, 4.],
        ..Default::default()
    });
    let bytes = xgc_store::save_world_with_bytes(&map.0.join(&a.path), &data).unwrap();
    a.bytes = bytes.len() as u64;
    a.digest = xgc_asset::content_digest(&bytes);
    let mut sim = Simulation::new(World::new_in_cell(A));
    let mut stream = CellStream::new(
        &asset_paths(Some(&map.0), &[]),
        sim.world_mut(),
        [a, map.file(B, 3)],
        LIMIT,
    )
    .unwrap();
    enter(&mut stream, &mut sim, A);
    for origin in [B, A, B, A] {
        stream.request(origin, [A, B]).unwrap();
        stream.wait_ready().unwrap();
        stream.try_commit(&mut sim).unwrap().unwrap();
        assert!(stream.saved_progress().changed.is_empty());
    }
}

#[test]
fn a_velocity_without_a_body_survives_eviction_and_reset() {
    use xgc_world::Velocity;
    let map = Map::new("velocity");
    let mut world = World::new();
    world.reserve_entity_ids(1);
    let initial = [1., 0., 0.];
    world.spawn((Transform::default(), Velocity { linear: initial }));
    let path = map.0.join("velocity.json");
    let bytes = xgc_store::save_world_with_bytes(&path, &world.world_data()).unwrap();
    let first = EntityId::from_raw(1);
    let file = CellFile {
        cell: A,
        path: path.file_name().unwrap().to_str().unwrap().into(),
        first,
        count: 1,
        bytes: bytes.len() as u64,
        digest: xgc_asset::content_digest(&bytes),
    };
    let mut sim = Simulation::new(World::new_in_cell(A));
    let mut stream = CellStream::new(
        &asset_paths(Some(&map.0), &[]),
        sim.world_mut(),
        [file, map.file(B, 3)],
        LIMIT,
    )
    .unwrap();
    enter(&mut stream, &mut sim, A);
    for speed in [initial, [3., 0., 0.], [0.; 3], initial] {
        let key = sim.world().key(first).unwrap();
        sim.world_mut().get_mut::<Velocity>(key).unwrap().linear = speed;
        enter(&mut stream, &mut sim, B);
        assert_eq!(
            stream.saved_progress().changed.len(),
            usize::from(speed != initial)
        );
        enter(&mut stream, &mut sim, A);
        let key = sim.world().key(first).unwrap();
        assert_eq!(sim.world().get::<Velocity>(key).unwrap().linear, speed);
    }
}

#[test]
fn transfers_are_counted_against_the_combined_residency_limit() {
    let map = Map::new("budget");
    let mut sim = Simulation::new(World::new_in_cell(A));
    let mut stream = CellStream::new(
        &asset_paths(Some(&map.0), &[]),
        sim.world_mut(),
        [map.file(A, 1), map.file(B, 3), map.file(C, 5)],
        CellLimits {
            entities: 4,
            ..LIMIT
        },
    )
    .unwrap();
    enter(&mut stream, &mut sim, A);
    let key = sim.world().key(EntityId::from_raw(1)).unwrap();
    sim.world_mut().get_mut::<Transform>(key).unwrap().position[0] = 148.25;
    enter(&mut stream, &mut sim, B);
    assert_eq!(sim.world().len(), 4);
    assert!(stream.request(C, [C]).unwrap_err().contains("预算"));
    assert!(sim.world().is_alive(key));
    assert_eq!(ray(sim.world(), 20.25), Some(1));
    assert_eq!(stream.stats().peak_entities, 4);
}

#[test]
#[ignore = "独占计时，保留每次存读档和换区耗时"]
fn profile_modified_journey() {
    journey(false);
}

#[test]
#[ignore = "独占计时，60 Hz 逐步记录保存、回访和读档"]
fn profile_paced_journey() {
    journey(true);
}

fn journey(paced: bool) {
    use std::time::Instant;
    let map = Map::new("timed");
    seed(&map);
    fs::write(
        map.0.join("progress.lua"),
        r#"
        local write=true
        function update(ctx)
            if write then
                assert(save_set(ctx, "checkpoint", 19))
                assert(entity_save_set(ctx, 1, "fuel", 37))
                assert(save_game(ctx, "journey")==nil)
            else
                assert(load_game(ctx, "journey")==nil)
            end
            write = not write
        end
    "#,
    )
    .unwrap();
    let mut r = host(&map.0);
    travel(&mut r, A, &[A, B]);
    move_car(&mut r);
    r.apply_commands(vec![Command::Despawn {
        entity: EntityId::from_raw(4),
    }])
    .unwrap();
    travel(&mut r, B, &[B]);
    travel(&mut r, C, &[C]);
    let root = profile(&map.0).root().unwrap();
    let path = xgc_store::save_slot_path(&root, "journey").unwrap();
    let mut trials = Vec::new();
    let mut stages = Vec::new();
    let mut slots = Vec::new();
    let mut starts = Vec::new();
    let epoch = Instant::now();
    let mut pace = |step: u32| {
        if paced {
            let at = epoch + std::time::Duration::from_secs_f64(f64::from(step) / 60.);
            std::thread::sleep(at.saturating_duration_since(Instant::now()));
            starts.push(epoch.elapsed().as_nanos() as u64);
        }
    };
    for i in 0..100 {
        pace(i * 2);
        let begin = Instant::now();
        r.submit_step().unwrap();
        let save_ns = begin.elapsed().as_nanos();
        r.wait_for_save();
        let done_ns = begin.elapsed().as_nanos();
        let timing = r.last_save_times().expect("本次写入必须成功");
        stages.push((save_ns, done_ns, timing));
        assert_eq!(r.last_save_succeeded(), Some(true));
        assert_eq!(r.drain_save_errors().count(), 0);
        let bytes = fs::metadata(&path).unwrap().len();
        let raw = fs::read(&path).unwrap();
        assert!(timing.write.replaced);
        assert_eq!(timing.write.bytes, raw.len());
        slots.push(xgc_asset::content_digest(&raw));
        pace(2 * i + 1);
        let begin = Instant::now();
        travel(&mut r, B, &[B]);
        let revisit_ns = begin.elapsed().as_nanos();
        let old = r.world().key(EntityId::from_raw(1)).unwrap();
        assert_eq!(ray(r.world(), 20.25), Some(1));
        assert!(r.world().key(EntityId::from_raw(4)).is_none());
        let begin = Instant::now();
        r.step().unwrap();
        let load_ns = begin.elapsed().as_nanos();
        assert_eq!(r.drain_save_errors().count(), 0);
        assert_eq!(r.world().origin(), C);
        assert!(!r.world().is_alive(old));
        assert_eq!(ray(r.world(), 8.), Some(5));
        let progress = r.cell_stream().unwrap().saved_progress();
        assert_eq!(progress.changed.len(), 2);
        assert_eq!(progress.removed, [4]);
        assert_eq!(
            progress.changed[0].entity.vars["fuel"],
            SaveValue::Number(37.)
        );
        trials.push((done_ns, revisit_ns, load_ns, bytes));
    }
    println!("journey_ns={}", serde_json::to_string(&trials).unwrap());
    println!(
        "save_phases={}",
        serde_json::json!({"stages":stages, "slots":slots,"starts":starts})
    );
}

#[test]
fn two_process_journey() {
    if let Some(root) = std::env::var_os("XGC_CELL_TEST_ROOT") {
        let path = PathBuf::from(root);
        if std::env::var("XGC_CELL_TEST_ACTION").unwrap() == "write" {
            write(&path);
        } else {
            read(&path);
        }
        return;
    }
    let map = Map::new("restart");
    seed(&map);
    for action in ["write", "read"] {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "persistence::two_process_journey", "--nocapture"])
            .env("XGC_CELL_TEST_ROOT", &map.0)
            .env("XGC_CELL_TEST_ACTION", action)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && stdout.contains("1 passed"),
            "{action} {stdout} {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}
