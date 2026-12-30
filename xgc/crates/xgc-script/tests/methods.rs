#[path = "../../../tests/support/scratch.rs"]
mod scratch;
use scratch::Scratch;
use xgc_script::ScriptRuntime;
use xgc_world::{Script, Transform, World};

#[test]
fn direct_lua_methods_expose_only_registered_signatures() {
    use std::{cell::RefCell, rc::Rc};
    let mut world = World::new();
    world.spawn((xgc_world::Velocity {
        linear: [3., 4., 0.],
    },));
    let host = xgc_script::LuaHost::with_world(Rc::new(RefCell::new(world))).unwrap();
    host.run(
        "methods",
        r#"
        local list = xgc.methods(0, "core.velocity")
        assert(list[1].name == "speed" and list[1].returns == "f32")
        assert(xgc.invoke(0,"core.velocity","speed")==5)
        xgc.invoke(0,"core.velocity","scale_speed",2)
        assert(xgc.invoke(0,"core.velocity","speed")==10)
        assert(not pcall(xgc.invoke,0,"core.velocity","scale_speed",1/0))
    "#,
    )
    .unwrap();
}

#[test]
fn failed_mount_restores_reflected_receiver() {
    let dir = Scratch::new();
    std::fs::write(
        dir.0.join("bad.lua"),
        r#"
        xgc.invoke(0, "core.transform", "translate", {x=4,y=0,z=0})
        xgc.invoke(0, "core.transform", "translate", {x=3,y=0,z=0})
        xgc.remove(0, "core.transform")
        error("mount failed")
        "#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("after.lua"),
        r#"
        function update(ctx)
            xgc.invoke(0, "core.transform", "translate", {x=2,y=0,z=0})
        end
        "#,
    )
    .unwrap();
    let mut world = World::new();
    let key = world.spawn((
        Transform::default(),
        Script {
            paths: vec!["bad.lua".into(), "after.lua".into()],
        },
    ));
    let mut runtime = ScriptRuntime::new(&dir.0);
    runtime.run_frame(&mut world, 0.1);
    assert!(runtime.take_error().unwrap().contains("mount failed"));
    assert_eq!(world.get::<Transform>(key).unwrap().position, [2., 0., 0.]);
}

#[test]
fn removed_components_do_not_offer_methods_to_later_scripts() {
    let dir = Scratch::new();
    std::fs::write(
        dir.0.join("remove.lua"),
        "function start(ctx) xgc.remove(0, 'core.velocity') end",
    )
    .unwrap();
    std::fs::write(
        dir.0.join("check.lua"),
        r#"
        function start(ctx)
            assert(#xgc.methods(0, "core.velocity") == 0)
            assert(not pcall(xgc.invoke, 0, "core.velocity", "speed"))
        end
        "#,
    )
    .unwrap();
    let mut world = World::new();
    let key = world.spawn((
        xgc_world::Velocity::default(),
        Script {
            paths: vec!["remove.lua".into()],
        },
    ));
    world.spawn((Script {
        paths: vec!["check.lua".into()],
    },));
    let mut runtime = ScriptRuntime::new(&dir.0);
    runtime.run_frame(&mut world, 0.1);
    assert_eq!(runtime.take_error(), None);
    assert!(world.get::<xgc_world::Velocity>(key).is_none());
}

#[test]
fn event_actions_are_available_without_lua() {
    use xgc_world::{Actions, FiredAnimEvent, MethodAction, UiInteraction};
    let mut world = World::new();
    assert!(world.registry().by_name("logic.actions").is_some());
    let key = world.spawn((Transform::default(),));
    let target = world.entity(key).unwrap();
    let click = MethodAction {
        target,
        component: "core.transform".into(),
        method: "translate".into(),
        arguments: r#"[{"kind":"vec3","value":[1,2,3]}]"#.into(),
        ..Default::default()
    };
    let hit = MethodAction {
        animation: "hit".into(),
        ..click.clone()
    };
    let source = world.spawn((
        Actions {
            bindings: vec![click, hit],
        },
        UiInteraction {
            clicked: true,
            ..Default::default()
        },
    ));
    let mut runtime = ScriptRuntime::new(".");
    runtime.run_frame(&mut world, 0.1);
    assert_eq!(runtime.take_error(), None);
    assert_eq!(world.get::<Transform>(key).unwrap().position, [1., 2., 3.]);
    world.get_mut::<UiInteraction>(source).unwrap().clicked = false;
    let entity = world.entity(source).unwrap();
    for name in ["hit", "miss", "hit"] {
        world.push_animation_event(FiredAnimEvent {
            entity,
            name: name.into(),
        });
    }
    runtime.run_frame(&mut world, 0.1);
    assert_eq!(runtime.take_error(), None);
    assert_eq!(world.get::<Transform>(key).unwrap().position, [3., 6., 9.]);
    world.get_mut::<Actions>(source).unwrap().bindings[1].method = "local_position".into();
    runtime.run_frame(&mut world, 0.1);
    assert!(runtime.take_error().unwrap().contains("unavailable"));
    assert_eq!(world.get::<Transform>(key).unwrap().position, [3., 6., 9.]);
}

#[test]
fn lua_invokes_reflected_methods_in_order() {
    let dir = Scratch::new();
    std::fs::write(
        dir.0.join("call.lua"),
        r#"
function start(ctx)
    local id = self_id(ctx)
    local methods = xgc.methods(id, "core.transform")
    assert(methods[1].name == "translate" and methods[1].mutable)
    assert(methods[1].parameters[1].name == "delta" and methods[1].parameters[1].type == "vec3")
    assert(methods[2].returns == "vec3")
    assert(#xgc.methods(id, "core.velocity") == 0)
    xgc.set(id, "core.transform", "position", {x=1,y=2,z=3})
    assert(not pcall(xgc.invoke, id, "core.transform", "translate", "bad"))
    assert(not pcall(xgc.invoke, id, "core.transform", "hidden"))
    assert(not pcall(xgc.invoke, id, "core.velocity", "speed"))
    xgc.invoke(id, "core.transform", "translate", {x=2,y=0,z=0})
    assert(xgc.invoke(id, "core.transform", "local_position").x == 3)
    xgc.invoke(id, "core.transform", "translate", {x=1,y=0,z=0})
end
"#,
    )
    .unwrap();
    let mut world = World::new();
    let key = world.spawn((
        Transform::default(),
        Script {
            paths: vec!["call.lua".into()],
        },
    ));
    let mut runtime = ScriptRuntime::new(&dir.0);
    runtime.run_frame(&mut world, 0.1);
    assert_eq!(runtime.take_error(), None);
    assert_eq!(world.get::<Transform>(key).unwrap().position, [4., 2., 3.]);
}
