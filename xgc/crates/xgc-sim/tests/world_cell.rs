//! 常驻邻域平移必须在两次固定步之间整体生效，外部查询不应观察到半帧。
use xgc_sim::Simulation;
use xgc_world::{
    GlobalTransform, LightKind, Parent, PhysicsBody, RaycastQuery, SceneEnvironment, SceneLight,
    Slope, Transform, World, WorldCell, WorldPoint,
};

const HOME: WorldCell = WorldCell { x: 781, z: -782 };
const NEIGHBOUR: WorldCell = WorldCell { x: 782, z: -783 };

#[test]
fn canonical_boundaries_and_large_signed_distances() {
    let point = WorldPoint::new(WorldCell::ZERO, [-128., 15., -0.001]).unwrap();
    assert_eq!(point.cell(), WorldCell { x: -1, z: -1 });
    assert_eq!(point.offset(), [0., 15., 127.999]);
    assert_eq!(
        point.translated([128., 0., 0.001]).unwrap().offset(),
        [0., 15., 0.]
    );
    let far = WorldPoint::new(HOME, [32., 0., 96.]).unwrap();
    assert_eq!(far.relative_to(WorldCell::ZERO), [100_000., 0., -100_000.]);
    assert!((far.translated([0.001, 0., 0.]).unwrap().difference(far)[0] - 0.001).abs() < 1e-12);
    assert_eq!(
        serde_json::from_str::<WorldPoint>(&serde_json::to_string(&point).unwrap()).unwrap(),
        point
    );
    for x in [-1., 128.] {
        assert!(serde_json::from_value::<WorldPoint>(
            serde_json::json!({"cell":HOME,"offset":[x,0.,0.]})
        )
        .is_err());
    }
    assert!(WorldPoint::new(HOME, [0., f64::NAN, 0.]).is_err());
    let edge = WorldCell {
        x: i32::MIN,
        z: i32::MAX,
    };
    assert!(WorldPoint::new(edge, [-0.001, 0., 0.]).is_err());
    assert!(WorldPoint::new(edge, [0., 0., 128.]).is_err());
    assert_eq!(
        edge.relative_to(WorldCell {
            x: i32::MAX,
            z: i32::MIN
        })[2],
        f64::from(u32::MAX) * 128.
    );
}

fn pose(position: [f32; 3]) -> Transform {
    Transform {
        position,
        ..Default::default()
    }
}

fn ray(x: f32, z: f32) -> RaycastQuery {
    RaycastQuery {
        origin: [x, 8., z],
        direction: [0., -1., 0.],
        max_distance: 16.,
        exclude_entity: None,
        layer_mask: None,
    }
}

#[test]
fn crossing_preserves_hierarchy_lights_and_immediate_rays() {
    let mut world = World::new_in_cell(HOME);
    world.set_environment(SceneEnvironment {
        lights: vec![
            SceneLight {
                kind: LightKind::Point,
                position: [32., 3., 96.],
                ..Default::default()
            },
            SceneLight {
                kind: LightKind::Directional,
                position: [5.; 3],
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    let root = world.spawn((
        pose([32., 0., 96.]),
        GlobalTransform::default(),
        PhysicsBody {
            kind: "static".into(),
            shape: "cuboid".into(),
            half_extents: [1.; 3],
            ..Default::default()
        },
    ));
    let id = world.entity(root).unwrap();
    let local = pose([0.001, 0., 0.]);
    let child = world.spawn((local, Parent { entity: id }, GlobalTransform::default()));
    let slope = world.spawn((Slope {
        origin: [0.; 3],
        size: [10., 10.],
        rise: 2.,
    },));
    let mut sim = Simulation::new(world);
    sim.advance_with(Vec::new(), |_| {}).unwrap();
    for _ in 0..100 {
        for cell in [NEIGHBOUR, HOME] {
            let [x, _, z] = HOME.relative_to(cell).map(|f| f as f32);
            sim.rebase(cell);
            assert_eq!(sim.rebase(cell), [0.; 3]);
            let w = sim.world();
            assert_eq!(w.raycast(&ray(x + 32., z + 96.)).unwrap().entity, Some(id));
            assert!(w.raycast(&ray(x + 32. + 128., z + 96.)).is_none());
            assert_eq!(w.get::<Slope>(slope).unwrap().origin, [x, 0., z]);
            assert!((w.raycast(&ray(x + 5., z + 5.)).unwrap().distance - 7.).abs() < 1e-3);
            assert_eq!(w.environment().lights[0].position, [x + 32., 3., z + 96.]);
            assert_eq!(w.environment().lights[1].position, [5.; 3]);
            sim.advance_with(Vec::new(), |_| {}).unwrap();
            let w = sim.world();
            assert_eq!(w.get::<Transform>(child).unwrap().position, local.position);
            assert_eq!(
                w.world_point(w.get::<GlobalTransform>(root).unwrap().position)
                    .unwrap()
                    .relative_to(WorldCell::ZERO),
                [100_000., 0., -100_000.]
            );
            assert!(
                (w.get::<GlobalTransform>(child).unwrap().position[0] - x - 32. - 0.001).abs()
                    < 0.00001
            );
        }
    }
}

#[test]
fn parent_without_global_leaves_the_child_as_a_world_root() {
    let mut world = World::new_in_cell(HOME);
    let parent = world.spawn((Transform::default(),));
    let child = world.spawn((
        pose([32., 0., 96.]),
        GlobalTransform::default(),
        Parent {
            entity: world.entity(parent).unwrap(),
        },
    ));
    let mut sim = Simulation::new(world);
    sim.advance_with(Vec::new(), |_| {}).unwrap();
    let position = |sim: &Simulation| sim.world().get::<GlobalTransform>(child).unwrap().position;
    assert_eq!(position(&sim), [32., 0., 96.]);
    sim.rebase(NEIGHBOUR);
    assert_eq!(position(&sim), [-96., 0., 224.]);
    sim.advance_with(Vec::new(), |_| {}).unwrap();
    assert_eq!(position(&sim), [-96., 0., 224.]);
}

#[test]
fn snapshot_and_pending_restore_share_the_same_frame() {
    let mut world = World::new_in_cell(HOME);
    let key = world.spawn((
        pose([32., 4., 96.]),
        PhysicsBody {
            gravity_scale: 0.,
            ..Default::default()
        },
    ));
    let id = world.entity(key).unwrap();
    let mut sim = Simulation::new(world);
    sim.advance_with(Vec::new(), |_| {}).unwrap();
    sim.world_mut()
        .queue_body_restore(id, pose([30., 2., 93.]), [1., 0., 0.], [0.; 3]);
    sim.rebase(NEIGHBOUR);
    sim.advance_with(Vec::new(), |_| {}).unwrap();
    let key = sim.world().key(id).unwrap();
    let pos = sim.world().get::<Transform>(key).unwrap().position;
    assert!((pos[0] + 98. - xgc_sim::FIXED_DT).abs() < 0.001);
    assert_eq!(pos[2], 221.);
    let before = sim.world().body_motion(id).unwrap();
    assert!((before.linear[0] - 1.).abs() < 1e-5);
    sim.rebase(HOME);
    assert_eq!(sim.world().body_motion(id).unwrap().linear, before.linear);
    let snapshot = sim.world().snapshot();
    let mut copy = World::new();
    copy.restore_snapshot(&snapshot).unwrap();
    assert_eq!(copy.origin(), HOME);
    let hash = copy.state_hash();
    let mut empty = World::new_in_cell(HOME);
    let initial = empty.state_hash();
    empty.rebase_coordinates(NEIGHBOUR);
    assert_ne!(empty.state_hash(), initial);
    copy.rebase_coordinates(NEIGHBOUR);
    assert_ne!(copy.state_hash(), hash);
    copy.restore_snapshot(&snapshot).unwrap();
    assert_eq!(copy.state_hash(), hash);
}
