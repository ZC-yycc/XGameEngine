//! 分区在首个模拟步前就要能准确显示镜像根节点。
use super::*;

fn mesh_file(map: &Map, first: u64, pose: Transform, global: GlobalTransform) -> CellFile {
    let mut source = World::new();
    source.reserve_entity_ids(first);
    source.spawn((
        pose,
        global,
        xgc_world::MeshRenderer {
            model: "builtin://cube".into(),
        },
    ));
    let path = "mirror.json";
    let bytes = xgc_store::save_world_with_bytes(&map.0.join(path), &source.world_data()).unwrap();
    CellFile {
        cell: A,
        path: path.into(),
        first: EntityId::from_raw(first),
        count: 1,
        bytes: bytes.len() as u64,
        digest: xgc_asset::content_digest(&bytes),
    }
}

#[test]
fn mirrored_root_has_the_authored_pose_before_the_first_tick() {
    let map = Map::new("mirror");
    let pose = Transform {
        position: [17.25, 3., 4.],
        scale: [2., -3., 4.],
        ..Default::default()
    };
    let file = mesh_file(&map, 1, pose, GlobalTransform::from_local(&pose));
    let mut sim = Simulation::new(World::new_in_cell(A));
    let mut stream = CellStream::new(
        &asset_paths(Some(&map.0), &[]),
        sim.world_mut(),
        [file, map.file(B, 3)],
        LIMIT,
    )
    .unwrap();
    let key = |sim: &Simulation| sim.world().key(EntityId::from_raw(1)).unwrap();
    let verify = |sim: &Simulation| {
        let local = sim.world().get::<Transform>(key(sim)).unwrap();
        assert_eq!(local.scale, pose.scale);
        assert_eq!(
            sim.world().get::<GlobalTransform>(key(sim)),
            Some(&GlobalTransform::from_local(local))
        );
    };
    enter(&mut stream, &mut sim, A);
    verify(&sim);
    // 单独修改高度。镜像轴和四元数在重入、卸载、原点改变时都要保留。
    let old = key(&sim);
    sim.world_mut().get_mut::<Transform>(old).unwrap().position[1] += 2.;
    enter(&mut stream, &mut sim, B);
    stream.request(B, [A, B]).unwrap();
    stream.wait_ready().unwrap();
    stream.try_commit(&mut sim).unwrap().unwrap();
    assert!(!sim.world().is_alive(old));
    verify(&sim);
    assert_eq!(
        sim.world()
            .get::<GlobalTransform>(key(&sim))
            .unwrap()
            .position,
        [-110.75, 5., 4.]
    );
    enter(&mut stream, &mut sim, A);
    verify(&sim);
    // 活物跨区保留句柄，此时也不应使用碰撞体的矩阵分解改写显示变换。
    let retained = key(&sim);
    sim.world_mut()
        .get_mut::<Transform>(retained)
        .unwrap()
        .position[0] += 128.;
    enter(&mut stream, &mut sim, B);
    assert_eq!(retained, key(&sim));
    verify(&sim);
}

#[test]
#[ignore = "独立显卡离屏读回，核对首个固定步之前的显示位置"]
fn first_visible_frame_matches_the_authored_root() {
    use xgc_render::{GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage};
    let map = Map::new("visible");
    let gpu = GpuContext::headless().unwrap();
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "cell-root",
            "rgba8unorm",
            320,
            180,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let image = |world: &World| {
        let mut renderer = Renderer::new(MeshCache::new(&map.0));
        let target = target.as_texture().unwrap();
        let stats = renderer.render(&gpu, target, world).unwrap();
        assert_eq!(stats.directional_shadow_passes, 4);
        gpu.read_texture_rgba8(target, 320, 180).unwrap()
    };
    let pose = Transform {
        position: [17.25, 3., 4.],
        scale: [2., -3., 4.],
        ..Default::default()
    };
    let mut world = World::new_in_cell(A);
    let camera = Transform {
        position: [17.25, 15., 4.],
        rotation: [
            -std::f32::consts::FRAC_1_SQRT_2,
            0.,
            0.,
            std::f32::consts::FRAC_1_SQRT_2,
        ],
        ..Default::default()
    };
    world.spawn((
        camera,
        GlobalTransform::from_local(&camera),
        xgc_world::Camera::default(),
    ));
    let mut sim = Simulation::new(world);
    let mut stream = CellStream::new(
        &asset_paths(Some(&map.0), &[]),
        sim.world_mut(),
        [mesh_file(&map, 10, pose, GlobalTransform::default())],
        LIMIT,
    )
    .unwrap();
    enter(&mut stream, &mut sim, A);
    let first = image(sim.world());
    let key = sim.world().key(EntityId::from_raw(10)).unwrap();
    *sim.world_mut().get_mut::<GlobalTransform>(key).unwrap() = GlobalTransform::default();
    let stale = image(sim.world());
    *sim.world_mut().get_mut::<GlobalTransform>(key).unwrap() = GlobalTransform::from_local(&pose);
    let reference = image(sim.world());
    let diff = |a: &[u8]| {
        a.chunks_exact(4)
            .zip(reference.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count()
    };
    println!(
        "gpu={} stale={} first={} rgba={}",
        gpu.adapter_info().name,
        diff(&stale),
        diff(&first),
        xgc_asset::content_digest(&first)
    );
    assert!(diff(&stale) > 200);
    assert_eq!(diff(&first), 0);
}
