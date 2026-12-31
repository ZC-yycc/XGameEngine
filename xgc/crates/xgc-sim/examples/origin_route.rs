//! 以同一 2 km 路线测量根节点、跨层级毫米位移、固定步与射线查询。每次运行一个独立进程。
use std::time::Instant;
use xgc_sim::Simulation;
use xgc_world::{GlobalTransform, Parent, PhysicsBody, RaycastQuery, Transform, World};

const START: f64 = 100_000.0;
const LENGTH: usize = 2048;
const COUNT: usize = 4096;

fn pose(x: f64, y: f32, z: f32) -> Transform {
    Transform {
        position: [x as f32, y, z],
        ..Transform::default()
    }
}

fn main() {
    let position = |x| xgc_world::WorldPoint::new(xgc_world::WorldCell::ZERO, [x, 0., 0.]).unwrap();
    let initial = position(START);
    let mut world = World::new_in_cell(initial.cell());
    let start = initial.offset()[0];
    let actor = world.spawn((pose(start, 2., 0.), GlobalTransform::default()));
    let parent = world.entity(actor).unwrap();
    let child = world.spawn((
        pose(0.001, 1., 0.),
        Parent { entity: parent },
        GlobalTransform::default(),
    ));
    for i in 0..COUNT {
        let x = start + (i % 128) as f64 * 16. + 0.001;
        world.spawn((
            pose(x, 1., (i / 128) as f32 * 64. - 1024.),
            GlobalTransform::default(),
        ));
    }
    let mut road = Vec::new();
    for i in 0..=128 {
        let key = world.spawn((
            pose(start + i as f64 * 16. + 8., -0.5, 0.),
            GlobalTransform::default(),
            PhysicsBody {
                kind: "static".into(),
                shape: "cuboid".into(),
                half_extents: [8., 0.5, 3.],
                ..Default::default()
            },
        ));
        road.push(world.entity(key).unwrap());
    }
    let mut sim = Simulation::new(world);
    for _ in 0..24 {
        sim.advance_with(Vec::new(), |_| {}).unwrap();
    }
    let mut worst_root = 0_f64;
    let mut worst_child = 0_f64;
    let mut lost = 0;
    let mut samples = Vec::new();
    let mut hits = 0;
    let mut probe = |index: usize| {
        let absolute = START + index as f64 + 0.25 + 0.001;
        let t = Instant::now();
        let point = position(absolute);
        let shifted = point.cell() != sim.world().origin();
        let commit_ns = if shifted {
            let begin = Instant::now();
            sim.rebase(point.cell());
            begin.elapsed().as_nanos() as u64
        } else {
            0
        };
        let origin = sim.world().origin().relative_to(xgc_world::WorldCell::ZERO)[0];
        let local = point.relative_to(sim.world().origin())[0];
        sim.world_mut()
            .get_mut::<Transform>(actor)
            .unwrap()
            .position[0] = local as f32;
        sim.advance_with(Vec::new(), |_| {}).unwrap();
        let world = sim.world();
        let root_x = world.get::<GlobalTransform>(actor).unwrap().position[0];
        let child_x = world.get::<GlobalTransform>(child).unwrap().position[0];
        let hit = world
            .raycast(&RaycastQuery {
                origin: [root_x, 4., 0.],
                direction: [0., -1., 0.],
                max_distance: 8.,
                exclude_entity: None,
                layer_mask: None,
            })
            .unwrap_or_else(|| panic!("未命中道路 {index} at {root_x}"));
        let elapsed = t.elapsed().as_nanos() as u64;
        assert_eq!(hit.entity, Some(road[index / 16]));
        assert!((hit.distance - 4.).abs() < 0.001);
        hits += 1;
        worst_root = worst_root.max((f64::from(root_x) + origin - absolute).abs());
        worst_child = worst_child.max((f64::from(child_x - root_x) - 0.001).abs());
        if child_x == root_x {
            lost += 1;
        }
        samples.push((index, shifted, commit_ns, elapsed));
    };
    for i in (0..LENGTH).chain((1..=LENGTH).rev()) {
        probe(i);
    }
    // 100 次往返跨过离起点 96 m 的单元边界。
    for _ in 0..100 {
        probe(95);
        probe(96);
    }
    assert_eq!(lost, 0);
    assert!(worst_root < 0.00001 && worst_child < 0.00001);
    println!(
        "{}",
        serde_json::json!({
            "entities":sim.world().len(),"road":road.len(),"hits":hits,"lost":lost,
            "root_um":worst_root*1e6,"child_um":worst_child*1e6,"steps":samples
        })
    );
}
