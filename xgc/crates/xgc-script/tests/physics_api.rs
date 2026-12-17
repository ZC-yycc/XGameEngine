//! 旧脚本物理 API：刚体查询、碰撞层命令、会话重力与力类输入。
//!
//! 旧端直接改运行时物理或刚体句柄；XGC 把层写进帧末命令、把重力与施力登记到
//! 下一固定步的瞬态队列。测试同时钉住缺席实体静默 no-op、非有限值忽略和
//! 同帧 `xgc.add("core.layer")` 后立即 `set_layer` 不产生重复组件命令。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use xgc_base::layer::LayerIndex;
use xgc_base::EntityId;
use xgc_script::ScriptRuntime;
use xgc_world::{
    CollisionLayer, Name, PhysicsBody, PhysicsInput, RaycastHandle, RaycastHit, RaycastProvider,
    RaycastQuery, Script, World, DEFAULT_GRAVITY,
};

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xgc_lua_physics_{label}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn entity_id(world: &World, name: &str) -> EntityId {
    let mut found = None;
    world.for_each::<Name>(|key, value| {
        if value.value == name {
            found = Some(key);
        }
    });
    let key = found.unwrap_or_else(|| panic!("世界里没有叫 {name} 的实体"));
    world.entity(key).unwrap()
}

#[derive(Default)]
struct RecordingProvider {
    queries: Mutex<Vec<RaycastQuery>>,
}

impl RaycastProvider for RecordingProvider {
    fn raycast(&self, query: &RaycastQuery) -> Option<RaycastHit> {
        self.queries.lock().unwrap().push(*query);
        // 用一个可控桩区分命中 / 未命中：层掩码 0x10、退化方向或负距离时返回未命中，
        // 其余返回带全部字段的命中，专门验证 Lua 表的桥接与查询参数透传。
        if query.layer_mask == Some(0x10)
            || query.direction == [0.0, 0.0, 0.0]
            || query.max_distance < 0.0
        {
            return None;
        }
        Some(RaycastHit {
            entity: Some(EntityId::from_raw(42)),
            distance: 3.5,
            point: [4.0, 5.0, 6.0],
            normal: [0.0, 1.0, 0.0],
            is_sensor: true,
        })
    }
}

#[test]
fn physics_api_raycast_tables_and_queries_are_forwarded() {
    let dir = temp_dir("raycast_bridge");
    std::fs::write(
        dir.join("test.lua"),
        r#"function update(ctx)
    local h = raycast(ctx, 1, 2, 3, 0, -2, 0, 10)
    assert(h.hit == true)
    assert(math.abs(h.point.x - 4) < 1e-5 and math.abs(h.point.y - 5) < 1e-5 and math.abs(h.point.z - 6) < 1e-5)
    assert(math.abs(h.normal.y - 1) < 1e-5 and h.normal.x == 0 and h.normal.z == 0)
    assert(math.abs(h.distance - 3.5) < 1e-5)
    assert(h.entity == 42)
    assert(h.is_sensor == true)

    local m = raycast_masked(ctx, 0, 0, 0, 0, 0, -1, 5.5, 16)
    assert(m.hit == false)
    assert(m.distance == 0 and m.entity == 0 and m.is_sensor == false)
    assert(m.point.x == 0 and m.point.y == 0 and m.point.z == 0)
    assert(m.normal.x == 0 and m.normal.y == 1 and m.normal.z == 0)

    local z = raycast(ctx, 0, 0, 0, 0, 0, 0, 10)
    assert(z.hit == false and z.normal.y == 1 and z.entity == 0)
    local n = raycast(ctx, 0, 0, 0, 0, 0, -1, -1)
    assert(n.hit == false and n.normal.y == 1)
end
"#,
    )
    .unwrap();

    let provider = Arc::new(RecordingProvider::default());
    let mut world = World::new();
    world.spawn((
        Name {
            value: "caster".into(),
        },
        Script {
            paths: vec!["test.lua".into()],
        },
    ));
    world.set_raycast_handle(RaycastHandle::new(provider.clone()));

    let mut runtime = ScriptRuntime::new(&dir);
    runtime.run_frame(&mut world, 1.0 / 60.0);
    let error = runtime.take_error();
    assert!(error.is_none(), "{error:?}");

    let queries = provider.queries.lock().unwrap();
    assert_eq!(queries.len(), 4);
    assert_eq!(queries[0].origin, [1.0, 2.0, 3.0]);
    assert_eq!(queries[0].direction, [0.0, -2.0, 0.0]);
    assert_eq!(queries[0].max_distance, 10.0);
    assert_eq!(queries[0].exclude_entity, Some(EntityId::from_raw(0)));
    assert_eq!(queries[0].layer_mask, None);
    assert_eq!(queries[1].layer_mask, Some(0x10));
    assert_eq!(queries[1].max_distance, 5.5);
    assert_eq!(queries[1].exclude_entity, Some(EntityId::from_raw(0)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn physics_api_without_provider_returns_miss_sentinel() {
    let dir = temp_dir("raycast_miss");
    std::fs::write(
        dir.join("test.lua"),
        r#"function update(ctx)
    local h = raycast(ctx, 0, 10, 0, 0, -1, 0, 100)
    assert(h.hit == false)
    assert(h.point.x == 0 and h.point.y == 0 and h.point.z == 0)
    assert(h.normal.x == 0 and h.normal.y == 1 and h.normal.z == 0)
    assert(h.distance == 0 and h.entity == 0 and h.is_sensor == false)
    local m = raycast_masked(ctx, 0, 10, 0, 0, -1, 0, 100, 65535)
    assert(m.hit == false and m.normal.y == 1)
end
"#,
    )
    .unwrap();
    let mut world = World::new();
    world.spawn((
        Name {
            value: "caster".into(),
        },
        Script {
            paths: vec!["test.lua".into()],
        },
    ));
    let mut runtime = ScriptRuntime::new(&dir);
    runtime.run_frame(&mut world, 1.0 / 60.0);
    let error = runtime.take_error();
    assert!(error.is_none(), "{error:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn physics_api_stages_gravity_forces_and_layer_commands() {
    let dir = temp_dir("controls");
    std::fs::write(
        dir.join("test.lua"),
        r#"local frame = 0
function update(ctx)
    local me = self_id(ctx)
    local name = entity_name(ctx, me)
    frame = frame + 1
    if name == "body" then
        if frame == 1 then
            assert(has_physics(ctx, me) == true)
            assert(layer(ctx, me) == 0)
            local g = gravity(ctx)
            assert(g.x == 0 and math.abs(g.y + 9.81) < 1e-5 and g.z == 0)
            set_gravity(ctx, 1, -2.5, 3)
            local g2 = gravity(ctx)
            assert(g2.x == 1 and g2.y == -2.5 and g2.z == 3)
            set_gravity(ctx, 0/0, 0, 0)

            apply_force(ctx, me, 1, 2, 3)
            apply_force(ctx, me, 0/0, 0, 0)
            apply_impulse(ctx, me, 4, 5, 6)
            add_torque(ctx, me, 7, 8, 9)

            local missing = 999999
            assert(has_physics(ctx, missing) == false)
            assert(layer(ctx, missing) == nil)
            assert(set_layer(ctx, missing, 2) == false)
            apply_force(ctx, missing, 1, 1, 1)
            apply_impulse(ctx, missing, 1, 1, 1)
            add_torque(ctx, missing, 1, 1, 1)
        else
            local g = gravity(ctx)
            assert(g.x == 1 and g.y == -2.5 and g.z == 3)
        end
    elseif name == "layered" then
        if frame == 1 then
            assert(has_physics(ctx, me) == false)
            assert(layer(ctx, me) == 5)
            assert(set_layer(ctx, me, 34) == true)
            assert(layer(ctx, me) == 2)
            apply_impulse(ctx, me, 1, 1, 1)
        else
            assert(layer(ctx, me) == 2)
        end
    elseif name == "added" then
        if frame == 1 then
            assert(layer(ctx, me) == 0)
            xgc.add(me, "core.layer")
            assert(set_layer(ctx, me, 99) == true)
            assert(layer(ctx, me) == 3)
        else
            assert(layer(ctx, me) == 3)
        end
    end
end
"#,
    )
    .unwrap();

    let mut world = World::new();
    world.spawn((
        Name {
            value: "body".into(),
        },
        PhysicsBody::default(),
        Script {
            paths: vec!["test.lua".into()],
        },
    ));
    world.spawn((
        Name {
            value: "layered".into(),
        },
        CollisionLayer {
            index: LayerIndex::new(5).unwrap(),
        },
        Script {
            paths: vec!["test.lua".into()],
        },
    ));
    world.spawn((
        Name {
            value: "added".into(),
        },
        Script {
            paths: vec!["test.lua".into()],
        },
    ));
    let body_id = entity_id(&world, "body");

    let mut runtime = ScriptRuntime::new(&dir);
    runtime.run_frame(&mut world, 1.0 / 60.0);
    let error = runtime.take_error();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(world.physics_gravity(), [1.0, -2.5, 3.0]);

    let inputs: Vec<_> = world.drain_physics_inputs().collect();
    assert_eq!(
        inputs
            .iter()
            .map(|(entity, _, input)| (*entity, *input))
            .collect::<Vec<_>>(),
        vec![
            (body_id, PhysicsInput::Force([1.0, 2.0, 3.0])),
            (body_id, PhysicsInput::Impulse([4.0, 5.0, 6.0])),
            (body_id, PhysicsInput::Torque([7.0, 8.0, 9.0])),
        ]
    );

    for (name, expected) in [("layered", 2), ("added", 3)] {
        let key = world.key(entity_id(&world, name)).unwrap();
        assert_eq!(
            world.get::<CollisionLayer>(key).unwrap().index.raw(),
            expected,
            "{name}"
        );
    }

    runtime.run_frame(&mut world, 1.0 / 60.0);
    let error = runtime.take_error();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(world.physics_gravity(), [1.0, -2.5, 3.0]);
    assert!(world.drain_physics_inputs().next().is_none());
    assert_eq!(world.physics_gravity(), [1.0, -2.5, 3.0]);
    assert_ne!(DEFAULT_GRAVITY, world.physics_gravity());
    let _ = std::fs::remove_dir_all(&dir);
}
