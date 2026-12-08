use std::cell::RefCell;
use std::rc::Rc;

use glam::{DMat4, DQuat, DVec3, Quat};
use xgc_base::EntityId;
use xgc_script::{
    euler_to_quat, local_position, quat_to_euler, world_position, EntityView, LuaHost, ScriptView,
};
use xgc_world::{GlobalTransform, Parent, Transform, World};

fn point(value: [f32; 3]) -> DVec3 {
    DVec3::from_array(value.map(f64::from))
}

fn quat(value: [f32; 4]) -> DQuat {
    DQuat::from_array(value.map(f64::from)).normalize()
}

fn matrix(local: Transform) -> DMat4 {
    DMat4::from_scale_rotation_translation(
        point(local.scale),
        quat(local.rotation),
        point(local.position),
    )
}

fn assert_near(actual: DVec3, expected: DVec3) {
    assert!(
        actual
            .to_array()
            .into_iter()
            .zip(expected.to_array())
            .all(|(a, b)| (a - b).abs() < 3e-5),
        "实际 {actual:?}，预期 {expected:?}"
    );
}

fn staged_lua(world: &World, id: EntityId) -> (LuaHost, Rc<RefCell<ScriptView>>) {
    let mut view = ScriptView::default();
    view.entities.extend(world.entity_keys().map(|(id, key)| {
        let local = world.get::<Transform>(key);
        EntityView {
            id: id.raw(),
            position: local.map(|local| local.position),
            rotation: local.copied().unwrap_or_default().rotation,
            scale: local.map(|local| local.scale),
            parent: world.get::<Parent>(key).map(|parent| parent.entity),
            ..EntityView::default()
        }
    }));
    let view = Rc::new(RefCell::new(view));
    let host = LuaHost::with_commands_and_view(
        Rc::new(RefCell::new(Vec::new())),
        Rc::clone(&view),
        id.raw(),
    )
    .unwrap();
    (host, view)
}

fn lua_position(host: &LuaHost) -> [f32; 3] {
    let (x, y, z) = host
        .eval("local p = entity_pos(nil, self_id(nil)); return p.x, p.y, p.z")
        .unwrap();
    [x, y, z]
}

#[test]
fn live_and_staged_points_match_a_full_affine_oracle() {
    let mut world = World::new();
    let mut root = Transform {
        position: [3.25, -2.5, 1.0],
        rotation: (Quat::from_rotation_y(0.65) * Quat::from_rotation_z(-0.22)).to_array(),
        scale: [-2.0, 0.75, 3.5],
    };
    // 故意给两个祖先无效的派生姿态，宿主阶段只能用局部链求解。
    let root_key = world.spawn((root, GlobalTransform::default()));
    let root_id = world.entity(root_key).unwrap();
    let pivot = Transform {
        position: [-0.5, 2.625, 1.75],
        rotation: (Quat::from_rotation_x(-0.4) * Quat::from_rotation_z(0.7)).to_array(),
        scale: [1.5, 0.5, 2.25],
    };
    let pivot_key = world.spawn((
        pivot,
        Parent { entity: root_id },
        GlobalTransform::default(),
    ));
    let pivot_id = world.entity(pivot_key).unwrap();
    let local = Transform {
        position: [0.5, -1.75, 2.125],
        ..Transform::default()
    };
    let child_key = world.spawn((local, Parent { entity: pivot_id }));
    let child_id = world.entity(child_key).unwrap();
    let mut scratch = Vec::with_capacity(8);
    let capacity = scratch.capacity();

    // 独立 oracle 做一次完整仿射连乘和矩阵求逆，不能只测两个入口互为逆。
    let affine = matrix(root) * matrix(pivot);
    let live = world_position(&world, child_id, &mut scratch).unwrap();
    assert_near(point(live), affine.transform_point3(point(local.position)));
    let target = [live[0], live[1] + 0.625, live[2]];
    assert_near(
        point(local_position(&world, child_id, target, &mut scratch)),
        affine.inverse().transform_point3(point(target)),
    );
    assert_eq!(scratch.capacity(), capacity);

    let (host, view) = staged_lua(&world, child_id);
    assert_eq!(
        lua_position(&host).map(f32::to_bits),
        live.map(f32::to_bits)
    );
    host.set_global("root_id", root_id.raw()).unwrap();
    host.run(
        "stage_parent",
        "xgc.set(root_id, 'core.transform', 'scale', {x = -1.375, y = 2.125, z = 1.25})",
    )
    .unwrap();
    root.scale = [-1.375, 2.125, 1.25];
    let staged_affine = matrix(root) * matrix(pivot);
    let staged = lua_position(&host);
    assert_near(
        point(staged),
        staged_affine.transform_point3(point(local.position)),
    );
    host.run(
        "stage_child",
        "local p = entity_pos(nil, self_id(nil)); set_pos(nil, p.x, p.y + 0.625, p.z)",
    )
    .unwrap();
    let staged_target = point([staged[0], staged[1] + 0.625, staged[2]]);
    let staged_local = view
        .borrow()
        .entity(child_id.raw())
        .unwrap()
        .position
        .unwrap();
    assert_near(
        point(staged_local),
        staged_affine.inverse().transform_point3(staged_target),
    );
    assert_near(point(lua_position(&host)), staged_target);
    assert_eq!(
        world_position(&world, child_id, &mut scratch)
            .unwrap()
            .map(f32::to_bits),
        live.map(f32::to_bits)
    );
}

#[test]
fn inverse_checks_the_full_chain_determinant() {
    for x_scale in [0.0, 1e-7] {
        let mut world = World::new();
        let root = Transform {
            position: [2.0, -1.0, 5.0],
            scale: [x_scale, 1.0, 1.0],
            ..Transform::default()
        };
        let pivot = Transform {
            position: [1.0, 3.0, -2.0],
            scale: [1e-6, 1.0, 1.0],
            ..Transform::default()
        };
        let root_key = world.spawn((root,));
        let root_id = world.entity(root_key).unwrap();
        let pivot_key = world.spawn((pivot, Parent { entity: root_id }));
        let pivot_id = world.entity(pivot_key).unwrap();
        let local = Transform {
            position: [4.0, 5.0, 6.0],
            ..Transform::default()
        };
        let child_key = world.spawn((local, Parent { entity: pivot_id }));
        let child_id = world.entity(child_key).unwrap();
        let affine = matrix(root) * matrix(pivot);
        assert!(affine.determinant().abs() <= 1e-12);
        let mut scratch = Vec::new();
        assert_near(
            point(world_position(&world, child_id, &mut scratch).unwrap()),
            affine.transform_point3(point(local.position)),
        );
        let target = [9.0, -8.0, 7.0];
        assert_eq!(
            local_position(&world, child_id, target, &mut scratch),
            target
        );
    }
}

#[test]
fn cycles_and_incomplete_chains_use_the_same_fallbacks() {
    let mut world = World::new();
    let absent = EntityId::from_raw(1000);
    let translated = Transform {
        position: [5.0, 6.0, 7.0],
        ..Transform::default()
    };
    let leaf = Transform {
        position: [3.0, -2.0, 4.0],
        ..Transform::default()
    };
    let a_key = world.spawn((translated, Parent { entity: absent }));
    let a = world.entity(a_key).unwrap();
    let b_key = world.spawn((translated, Parent { entity: a }));
    let b = world.entity(b_key).unwrap();
    world.get_mut::<Parent>(a_key).unwrap().entity = b;
    let cyclic_key = world.spawn((leaf, Parent { entity: a }));
    let cyclic = world.entity(cyclic_key).unwrap();
    let no_pose_key = world.spawn((Parent { entity: a },));
    let no_pose = world.entity(no_pose_key).unwrap();
    let partial_key = world.spawn((translated, Parent { entity: no_pose }));
    let partial = world.entity(partial_key).unwrap();
    let child_key = world.spawn((leaf, Parent { entity: partial }));
    let child = world.entity(child_key).unwrap();
    let orphan_key = world.spawn((leaf, Parent { entity: absent }));
    let orphan = world.entity(orphan_key).unwrap();
    let mut scratch = Vec::with_capacity(8);
    let target = [9.0, -8.0, 7.0];

    // 先填充 scratch，后续空链或环不能读到上一次的祖先。
    assert_near(
        point(world_position(&world, child, &mut scratch).unwrap()),
        matrix(translated).transform_point3(point(leaf.position)),
    );
    assert_near(
        point(local_position(&world, child, target, &mut scratch)),
        matrix(translated).inverse().transform_point3(point(target)),
    );
    for id in [cyclic, orphan] {
        assert_eq!(
            world_position(&world, id, &mut scratch),
            Some(leaf.position)
        );
        assert_eq!(local_position(&world, id, target, &mut scratch), target);
    }
    assert_eq!(
        world_position(&world, no_pose, &mut scratch),
        Some([0.0; 3])
    );
    assert_eq!(world_position(&world, absent, &mut scratch), None);
}

#[test]
fn local_yxz_matches_ordered_axis_matrices() {
    let degrees = [27.0_f32, -53.0, 18.0];
    let [x, y, z] = degrees.map(|angle| f64::from(angle).to_radians());
    let expected =
        DMat4::from_rotation_y(y) * DMat4::from_rotation_x(x) * DMat4::from_rotation_z(z);
    let rotation = euler_to_quat(degrees);
    let actual = DMat4::from_quat(quat(rotation));
    for axis in [DVec3::X, DVec3::Y, DVec3::Z] {
        assert_near(
            actual.transform_vector3(axis),
            expected.transform_vector3(axis),
        );
    }
    assert_near(
        point(quat_to_euler(rotation.map(|value| value * 8192.0))),
        point(degrees),
    );
}
