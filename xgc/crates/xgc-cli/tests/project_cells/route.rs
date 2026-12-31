//! 同一份山路在三个运行时入口的无休眠对照。仅在显式指定工作目录时生成。
use super::*;
use serde_json::json;
use std::time::Instant;
use xgc_reflect::{Component, Value};
#[path = "../../../xgc-host/examples/cell_route/fixture.rs"]
pub(super) mod fixture;

fn setup(root: &Path) {
    let source = root.join("Trail");
    let mut world = World::new();
    let pose = Transform {
        position: [192., 20., 192.],
        ..Default::default()
    };
    world.spawn((
        pose,
        GlobalTransform::from_local(&pose),
        StreamingSource {
            catalog: INDEX.into(),
        },
    ));
    let project = ProjectSession::create(&source, "main", &world, &[]).unwrap();
    let mut manifest = project.manifest().clone();
    manifest.next_entity_id = 1 + fixture::COUNT * (fixture::SIDE as u64).pow(2);
    save_project(project.manifest_path(), &manifest).unwrap();
    let cells = source.join("Cells");
    // 打破半米网格的可精确表示特性，覆盖反复跨界时的舍入修正。
    fixture::make(&cells, 0.1);
    let entries: Vec<fixture::Entry> =
        serde_json::from_slice(&fs::read(cells.join("fixture.json")).unwrap()).unwrap();
    let workers = std::env::var("XGC_WORKERS").unwrap().parse().unwrap();
    let catalog = CellCatalog {
        materials: vec![],
        radius: 1,
        limits: CellLimits {
            workers,
            slots: 12,
            entities: 12 * fixture::COUNT as usize,
            source_bytes: 1_600_000,
        },
        files: entries
            .into_iter()
            .map(|e| CellFile {
                cell: WorldCell {
                    x: e.cell.x - fixture::HOME.x,
                    z: e.cell.z - fixture::HOME.z,
                },
                first: EntityId::from_raw(e.first),
                path: format!("Cells/{}", e.file.display()),
                count: fixture::COUNT as usize,
                bytes: e.bytes,
                digest: e.digest,
            })
            .collect(),
    };
    fs::write(source.join(INDEX), serde_json::to_vec(&catalog).unwrap()).unwrap();
    let out = root.join("cooked");
    let status = Command::new(env!("CARGO_BIN_EXE_xgc"))
        .arg("pack")
        .args([&source, &out])
        .status()
        .unwrap();
    assert!(status.success());
    archive(&out, root);
}

#[test]
#[ignore = "独占测量时执行"]
fn measure() {
    let base = PathBuf::from(std::env::var_os("XGC_TRAIL").unwrap());
    let mode = std::env::var("XGC_TRIAL").unwrap();
    if mode == "setup" {
        fs::create_dir(&base).unwrap();
        return setup(&base);
    }
    let mut runner = match mode.as_str() {
        "native" => native(&base.join("Trail")),
        "directory" => mounted(&base.join("cooked")),
        "archive" => mounted(&base.join("Ridge.xgpak")),
        _ => panic!("来源错误"),
    };
    runner.prepare_streaming().unwrap();
    let mut previous = runner.cell_stream().unwrap().stats();
    let mut frames = Vec::new();
    let mut events = Vec::new();
    for (i, p) in fixture::route().into_iter().step_by(8).enumerate() {
        let origin = runner.world().origin();
        let center = WorldCell {
            x: p[0] / 128,
            z: p[1] / 128,
        };
        let pose = [
            (p[0] - 128 * origin.x) as f64,
            20.,
            (p[1] - 128 * origin.z) as f64,
        ];
        runner
            .apply_commands(vec![xgc_world::Command::SetField {
                entity: EntityId::from_raw(0),
                component: Transform::ID,
                field: "position".into(),
                value: Value::Vec3(pose),
            }])
            .unwrap();
        let start = Instant::now();
        runner.step().unwrap();
        let elapsed = start.elapsed().as_nanos() as u64;
        frames.push(elapsed);
        assert_eq!(runner.world().origin(), center);
        if center == origin {
            continue;
        }
        let stream = runner.cell_stream().unwrap();
        let stats = stream.stats();
        assert_eq!(stream.resident().count(), 9);
        assert!(stream
            .resident()
            .all(|c| c.x.abs_diff(center.x) <= 1 && c.z.abs_diff(center.z) <= 1));
        let hit = runner
            .world()
            .raycast(&RaycastQuery {
                origin: [64., 20., 64.],
                direction: [0., -1., 0.],
                max_distance: 30.,
                layer_mask: None,
                exclude_entity: None,
            })
            .unwrap();
        assert_eq!(
            hit.entity.unwrap().raw(),
            1 + (center.z * fixture::SIDE + center.x) as u64 * fixture::COUNT
        );
        events.push([
            i as u64,
            stats.wait_ns - previous.wait_ns,
            stats.commit_ns - previous.commit_ns,
            elapsed,
        ]);
        previous = stats;
    }
    let stats = runner.cell_stream().unwrap().stats();
    let p99 = {
        frames.sort_unstable();
        frames[(frames.len() * 99).div_ceil(100) - 1]
    };
    assert_eq!(stats.failures, 0);
    assert_eq!(stats.jobs, 9 + events.len() as u64 * 3);
    println!(
        "TRAIL {}",
        json!({"steps":frames.len(),"step_p99_ns":p99,"events":events,"stats":stats})
    );
}
