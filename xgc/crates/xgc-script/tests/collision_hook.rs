//! 碰撞钩子：`on_collision_enter/exit(ctx, other)` 必须收到数字 ID，`entity_name` 可用。

#[path = "../../../tests/support/scratch.rs"]
mod scratch;
use scratch::Scratch;

use xgc_script::ScriptRuntime;
use xgc_world::{CollisionEvent, Script, Transform, Velocity, World};

#[test]
fn collision_hooks_receive_the_other_entity_and_entity_name() {
    let dir = Scratch::new();
    std::fs::write(
        dir.0.join("hit.lua"),
        "function on_collision_enter(ctx, other)\n  local name = entity_name(ctx, other)\n  if name ~= 'trigger' then error('bad other: ' .. tostring(other)) end\n  set_velocity(ctx, self_id(ctx), 7.0, 0.0, 0.0)\nend\nfunction on_collision_exit(ctx, other)\n  set_velocity(ctx, self_id(ctx), 0.0, 0.0, 0.0)\nend\n",
    )
    .unwrap();
    let mut world = World::new();
    let entity = world.spawn((
        Transform::default(),
        Velocity::default(),
        Script {
            paths: vec!["hit.lua".into()],
        },
    ));
    let id = world.entity(entity).unwrap();
    let trigger = world.spawn((
        Transform::default(),
        xgc_world::Name {
            value: "trigger".to_string(),
        },
    ));
    let other = world.entity(trigger).unwrap();

    let mut runtime = ScriptRuntime::new(&dir.0);
    runtime.run_frame(&mut world, 1.0 / 60.0);
    world.push_collision_event(CollisionEvent {
        entity: id,
        other,
        enter: true,
    });
    runtime.run_frame(&mut world, 1.0 / 60.0);
    assert!(runtime.take_error().is_none());
    assert_eq!(
        world.get::<Velocity>(entity).unwrap().linear,
        [7.0, 0.0, 0.0]
    );

    world.push_collision_event(CollisionEvent {
        entity: id,
        other,
        enter: false,
    });
    runtime.run_frame(&mut world, 1.0 / 60.0);
    assert!(runtime.take_error().is_none());
    assert_eq!(
        world.get::<Velocity>(entity).unwrap().linear,
        [0.0, 0.0, 0.0]
    );
}
