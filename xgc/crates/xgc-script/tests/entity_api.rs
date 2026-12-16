//! 旧脚本实体 / 变换 API：自变换、查询、生成、销毁与改父。
//!
//! 旧端 `ctx.rs` 直接改运行时 `Scene`，XGC 全部落到帧末命令队列；
//! 这里既断言同一帧内的视图语义，也断言结算后的世界组件字段。

use std::path::{Path, PathBuf};

use xgc_base::{EntityId, EntityKey};
use xgc_script::ScriptRuntime;
use xgc_world::{BodyKind, MeshRenderer, Name, Parent, PhysicsBody, Script, Transform, World};

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xgc_lua_entity_{label}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_script(dir: &Path, body: &str) {
    std::fs::write(
        dir.join("test.lua"),
        format!("function update(ctx)\n{body}\nend\n"),
    )
    .unwrap();
}

fn by_name(world: &World, name: &str) -> Option<EntityKey> {
    let mut found = None;
    world.for_each::<Name>(|key, value| {
        if value.value == name {
            found = Some(key);
        }
    });
    found
}

fn entity_id(world: &World, name: &str) -> EntityId {
    let key = by_name(world, name).unwrap_or_else(|| panic!("世界里没有叫 {name} 的实体"));
    world
        .entity(key)
        .unwrap_or_else(|| panic!("实体键失效：{name}"))
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn self_transform_api_converts_world_and_local_like_the_old_context() {
    let dir = temp_dir("self");
    write_script(
        &dir,
        r#"
local p = pos(ctx)
assert(math.abs(p.x - 10) < 1e-4 and math.abs(p.z + 2) < 1e-4, "world pos")
local lp = local_pos(ctx)
assert(math.abs(lp.x - 1) < 1e-4 and math.abs(lp.y) < 1e-4 and math.abs(lp.z) < 1e-4)
local s = scale(ctx)
assert(math.abs(s.x - 1) < 1e-4)
assert(self_name(ctx) == "driver")
local f, r, u = forward(ctx), right(ctx), up(ctx)
assert(math.abs(f.x - 1) < 1e-4 and math.abs(f.z) < 1e-4 and math.abs(r.z + 1) < 1e-4 and math.abs(u.y - 1) < 1e-4)
set_local_pos(ctx, 0, 1, 0)
translate(ctx, 0, 0, 1)
rotate(ctx, 0, 90, 0)
set_scale(ctx, 2, 2, 2)
local lp2 = local_pos(ctx)
assert(math.abs(lp2.x + 0.5) < 1e-4 and math.abs(lp2.y - 1) < 1e-4 and math.abs(lp2.z) < 1e-4, "local_pos after translate")
"#,
    );
    let mut world = World::new();
    let parent = world.spawn((Transform {
        position: [10.0, 0.0, 0.0],
        rotation: xgc_script::euler_to_quat([0.0, 90.0, 0.0]),
        scale: [2.0, 2.0, 2.0],
    },));
    let parent_id = world.entity(parent).unwrap();
    world.spawn((
        Transform {
            position: [1.0, 0.0, 0.0],
            ..Default::default()
        },
        Name {
            value: "driver".into(),
        },
        Parent { entity: parent_id },
        Script {
            paths: vec!["test.lua".into()],
        },
    ));
    let driver = entity_id(&world, "driver");
    let mut runtime = ScriptRuntime::new(&dir);
    runtime.run_frame(&mut world, 1.0 / 60.0);
    assert!(runtime.take_error().is_none());
    let key = world.key(driver).unwrap();
    let transform = world.get::<Transform>(key).unwrap();
    assert!(
        close(transform.position[0], -0.5),
        "{:?}",
        transform.position
    );
    assert!(
        close(transform.position[1], 1.0),
        "{:?}",
        transform.position
    );
    assert!(
        close(transform.position[2], 0.0),
        "{:?}",
        transform.position
    );
    assert_eq!(transform.scale, [2.0, 2.0, 2.0]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn entity_api_spawns_queries_and_updates_entities() {
    let dir = temp_dir("spawn");
    write_script(
        &dir,
        r#"
local a = spawn_entity(ctx, "empty", "builtin://cube")
local b = spawn_entity_at(ctx, "moved", "Models/a.glb", 3, 0, 4)
local ball = spawn_ball(ctx, "ball", 0.5, 1, 2, 3)
local box = spawn_static_box(ctx, "box", 1, 2, 3, -1, 0, 0)
assert(a > 0 and b > a and ball > b and box > ball)
assert(entity_model(ctx, a) == "builtin://cube")
assert(entity_model(ctx, b) == "Models/a.glb")
assert(entity_model(ctx, 99999) == "")
assert(entity_pos(ctx, 99999).x == 0 and entity_scale(ctx, 99999).x == 1)
assert(entity_scale(ctx, ball).x == 1)
assert(math.abs(distance_to(ctx, b) - 5) < 1e-4)
local p = entity_pos(ctx, b)
assert(math.abs(p.x - 3) < 1e-4 and math.abs(p.y) < 1e-4 and math.abs(p.z - 4) < 1e-4)
set_entity_pos(ctx, b, 6, 0, 8)
assert(math.abs(entity_pos(ctx, b).x - 6) < 1e-4 and math.abs(entity_pos(ctx, b).z - 8) < 1e-4)
set_entity_rot(ctx, b, 0, 90, 0)
assert(math.abs(entity_rot(ctx, b).y - 90) < 1e-3)
local f = entity_forward(ctx, b)
assert(math.abs(f.x - 1) < 1e-4)
set_entity_scale(ctx, b, 2, 3, 4)
assert(entity_scale(ctx, b).y == 3)
set_entity_model(ctx, a, "Models/b.glb")
assert(entity_model(ctx, a) == "Models/b.glb")
assert(entity_at(ctx, -1) == 0)
assert(entity_at(ctx, 0) == self_id(ctx))
assert(entity_count(ctx) == 5)
"#,
    );
    let mut world = World::new();
    world.spawn((
        Transform::default(),
        Name {
            value: "driver".into(),
        },
        Script {
            paths: vec!["test.lua".into()],
        },
    ));
    let mut runtime = ScriptRuntime::new(&dir);
    runtime.run_frame(&mut world, 1.0 / 60.0);
    let error = runtime.take_error();
    assert!(error.is_none(), "{error:?}");

    let empty = world.key(entity_id(&world, "empty")).unwrap();
    let moved = world.key(entity_id(&world, "moved")).unwrap();
    let ball = world.key(entity_id(&world, "ball")).unwrap();
    let box_id = world.key(entity_id(&world, "box")).unwrap();
    assert_eq!(
        world.get::<MeshRenderer>(empty).unwrap().model,
        "Models/b.glb"
    );
    let transform = world.get::<Transform>(moved).unwrap();
    assert_eq!(transform.position, [6.0, 0.0, 8.0]);
    assert_eq!(transform.scale, [2.0, 3.0, 4.0]);
    let ball_body = world.get::<PhysicsBody>(ball).unwrap();
    assert_eq!(ball_body.kind(), BodyKind::Dynamic);
    assert_eq!(ball_body.shape, "ball");
    assert_eq!(ball_body.radius, 0.5);
    assert_eq!(world.get::<Transform>(ball).unwrap().scale, [1.0; 3]);
    let box_body = world.get::<PhysicsBody>(box_id).unwrap();
    assert_eq!(box_body.kind(), BodyKind::Static);
    assert_eq!(box_body.shape, "cuboid");
    assert_eq!(box_body.half_extents, [1.0, 2.0, 3.0]);
    assert_eq!(
        world.get::<Transform>(box_id).unwrap().scale,
        [2.0, 4.0, 6.0]
    );
    assert_eq!(
        world.get::<MeshRenderer>(ball).unwrap().model,
        "builtin://sphere"
    );
    assert_eq!(
        world.get::<MeshRenderer>(box_id).unwrap().model,
        "builtin://cube"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn destroy_removes_the_subtree_and_pending_spawns_in_the_same_frame() {
    let dir = temp_dir("destroy");
    write_script(
        &dir,
        r#"
local victim = entity_id(ctx, "victim")
local child = entity_id(ctx, "child")
assert(victim > 0 and child > 0)
destroy(ctx, victim)
assert(entity_id(ctx, "victim") == 0 and entity_id(ctx, "child") == 0)
assert(entity_pos(ctx, victim).x == 0 and entity_name(ctx, child) == "")
local ghost = spawn_entity(ctx, "ghost", "builtin://cube")
assert(ghost > 0 and entity_id(ctx, "ghost") == ghost)
destroy(ctx, ghost)
assert(entity_id(ctx, "ghost") == 0)
assert(entity_count(ctx) == 1)
"#,
    );
    let mut world = World::new();
    world.spawn((
        Transform::default(),
        Name {
            value: "driver".into(),
        },
        Script {
            paths: vec!["test.lua".into()],
        },
    ));
    let victim = world.spawn((
        Transform::default(),
        Name {
            value: "victim".into(),
        },
    ));
    let victim_id = world.entity(victim).unwrap();
    world.spawn((
        Transform::default(),
        Name {
            value: "child".into(),
        },
        Parent { entity: victim_id },
    ));
    let mut runtime = ScriptRuntime::new(&dir);
    runtime.run_frame(&mut world, 1.0 / 60.0);
    let error = runtime.take_error();
    assert!(error.is_none(), "{error:?}");
    assert!(by_name(&world, "victim").is_none());
    assert!(by_name(&world, "child").is_none());
    assert!(by_name(&world, "ghost").is_none());
    assert_eq!(world.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn set_parent_preserves_world_transform_and_rejects_cycles() {
    let dir = temp_dir("parent");
    write_script(
        &dir,
        r#"
local c = entity_id(ctx, "child")
local p = entity_id(ctx, "parent")
set_parent(ctx, c, p)
local lp = entity_scale(ctx, c)
assert(math.abs(lp.x - 1) < 1e-4 and math.abs(lp.y - 1) < 1e-4, "local scale")
local lr = entity_rot(ctx, c)
assert(math.abs(lr.x) < 1e-3 and math.abs(lr.y + 90) < 1e-3 and math.abs(lr.z) < 1e-3, "local rot")
set_parent(ctx, p, c)
assert(math.abs(entity_pos(ctx, p).x - 10) < 1e-4 and math.abs(entity_pos(ctx, p).z) < 1e-4, "cycle rejected")
assert(math.abs(entity_scale(ctx, p).x - 2) < 1e-4)
set_parent(ctx, c, 0)
local wp = entity_pos(ctx, c)
assert(math.abs(wp.x - 1) < 1e-4 and math.abs(wp.y - 2) < 1e-4 and math.abs(wp.z - 3) < 1e-4, "unparent world pos")
assert(math.abs(entity_scale(ctx, c).x - 2) < 1e-4, "unparent world scale")
assert(math.abs(entity_rot(ctx, c).y) < 1e-3, "unparent world rot")
"#,
    );
    let mut world = World::new();
    world.spawn((
        Transform::default(),
        Name {
            value: "driver".into(),
        },
        Script {
            paths: vec!["test.lua".into()],
        },
    ));
    let parent = world.spawn((
        Transform {
            position: [10.0, 0.0, 0.0],
            rotation: xgc_script::euler_to_quat([0.0, 90.0, 0.0]),
            scale: [2.0, 2.0, 2.0],
        },
        Name {
            value: "parent".into(),
        },
    ));
    let parent_id = world.entity(parent).unwrap();
    world.spawn((
        Transform {
            position: [1.0, 2.0, 3.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [2.0, 2.0, 2.0],
        },
        Name {
            value: "child".into(),
        },
    ));
    let parent_id0 = parent_id;
    let mut runtime = ScriptRuntime::new(&dir);
    runtime.run_frame(&mut world, 1.0 / 60.0);
    let error = runtime.take_error();
    assert!(error.is_none(), "{error:?}");
    let parent = world.key(parent_id0).unwrap();
    let parent_transform = world.get::<Transform>(parent).unwrap();
    assert_eq!(parent_transform.position, [10.0, 0.0, 0.0]);
    assert_eq!(parent_transform.scale, [2.0, 2.0, 2.0]);
    assert!(!world.has::<Parent>(parent));
    let child = world.key(entity_id(&world, "child")).unwrap();
    assert!(!world.has::<Parent>(child));
    let child_transform = world.get::<Transform>(child).unwrap();
    assert!(
        close(child_transform.position[0], 1.0),
        "{:?}",
        child_transform.position
    );
    assert!(close(child_transform.position[1], 2.0));
    assert!(close(child_transform.position[2], 3.0));
    assert_eq!(child_transform.scale, [2.0, 2.0, 2.0]);
    let rot = xgc_script::quat_to_euler(child_transform.rotation);
    assert!(close(rot[1], 0.0), "{rot:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
