//! 批脚本只有在成员和可写列都没有变化时才能复用上一帧的定位结果。

mod support;

use std::path::PathBuf;
use xgc_script::ScriptRuntime;
use xgc_world::{Component, Script, Transform, World};

struct Scripts(PathBuf);

impl Scripts {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = support::script_dir("batch_dispatch");
        for (name, source) in files {
            std::fs::write(dir.join(name), source).unwrap();
        }
        Self(dir)
    }
}

impl Drop for Scripts {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn mount(path: &str) -> Script {
    Script {
        paths: vec![path.into()],
    }
}

fn step(runtime: &mut ScriptRuntime, world: &mut World) {
    runtime.run_frame(world, 1.0 / 60.0);
    assert_eq!(runtime.take_error(), None);
}

const FORMULA: &str = r#"
local tick = 0
return {update = function(batch)
    tick = tick + 1
    batch:set_vec3_formula("core.transform.position",
        "linear", tick, 1, 0, "constant", 0, 0, 0, "constant", 0, 0, 0)
end}
"#;

#[test]
fn alternating_arrays_and_formulas_write_their_own_members() {
    let scripts = Scripts::new(&[
        (
            "odd.lua",
            &FORMULA.replace(
                "tick = tick + 1",
                "tick = tick + 1; if tick % 2 == 0 then return end",
            ),
        ),
        (
            "even.lua",
            r#"
            local tick = 0
            return {update = function(batch)
                tick = tick + 1
                if tick % 2 == 0 then
                    batch:set_vec3("core.transform.position", {50}, {0}, {0})
                end
            end}
        "#,
        ),
    ]);
    let mut runtime = ScriptRuntime::new(&scripts.0);
    let mut world = World::new();
    let a = world.spawn((Transform::default(), mount("odd.lua")));
    let b = world.spawn((Transform::default(), mount("even.lua")));
    for _ in 0..3 {
        step(&mut runtime, &mut world);
    }
    assert_eq!(world.get::<Transform>(a).unwrap().position[0], 3.0);
    assert_eq!(world.get::<Transform>(b).unwrap().position[0], 50.0);
    assert_eq!(
        world.entity_revision(world.entity(b).unwrap()),
        Some(world.revision() - 1)
    );
}

#[test]
fn a_failed_member_check_cannot_publish_a_partial_batch_on_retry() {
    let scripts = Scripts::new(&[
        (
            "initial.lua",
            &FORMULA.replace(
                "tick = tick + 1",
                "tick = tick + 1; if tick > 1 then return end",
            ),
        ),
        (
            "missing.lua",
            &FORMULA.replace(
                "tick = tick + 1",
                "tick = tick + 1; if tick == 1 then return end",
            ),
        ),
    ]);
    let mut runtime = ScriptRuntime::new(&scripts.0);
    let mut world = World::new();
    world.spawn((Transform::default(), mount("initial.lua")));
    world.spawn((Transform::default(), mount("missing.lua")));
    world.spawn((mount("missing.lua"),));
    step(&mut runtime, &mut world);
    let before = world.world_data();
    for _ in 0..2 {
        runtime.run_frame(&mut world, 1.0 / 60.0);
        assert!(runtime.take_error().is_some());
        assert_eq!(world.world_data(), before);
    }
}

#[test]
fn temporarily_detached_transforms_never_use_cached_rows() {
    let scripts = Scripts::new(&[("update.lua", FORMULA)]);
    let mut runtime = ScriptRuntime::new(&scripts.0);
    let mut world = World::new();
    let key = world.spawn((Transform::default(), mount("update.lua")));
    step(&mut runtime, &mut world);
    let revision = world.revision();
    let writes = world.extract_writes(&[Transform::ID]);
    runtime.run_frame(&mut world, 1.0 / 60.0);
    assert!(runtime.take_error().is_some());
    assert_eq!(world.revision(), revision);
    world.restore_writes(writes);
    assert_eq!(world.get::<Transform>(key).unwrap().position[0], 1.0);
    step(&mut runtime, &mut world);
    assert_eq!(world.get::<Transform>(key).unwrap().position[0], 3.0);
}

#[test]
fn removing_one_of_two_mounts_keeps_the_shared_member() {
    let scripts = Scripts::new(&[("update.lua", FORMULA)]);
    let mut runtime = ScriptRuntime::new(&scripts.0);
    let mut world = World::new();
    let mut script = mount("update.lua");
    script.paths.push("update.lua".into());
    let key = world.spawn((Transform::default(), script));
    step(&mut runtime, &mut world);
    assert_eq!(runtime.script_count(), 2);
    world.get_mut::<Script>(key).unwrap().paths.pop();
    step(&mut runtime, &mut world);
    assert_eq!(runtime.script_count(), 1);
    assert_eq!(world.get::<Transform>(key).unwrap().position[0], 2.0);
}

#[test]
fn multi_column_edits_refresh_stable_batch_mounts() {
    let scripts = Scripts::new(&[("update.lua", FORMULA)]);
    let mut runtime = ScriptRuntime::new(&scripts.0);
    let mut world = World::new();
    let key = world.spawn((Transform::default(), mount("update.lua")));
    step(&mut runtime, &mut world);
    world.for_each2_mut::<Transform, Script>(|_, _, script| script.paths.clear());
    step(&mut runtime, &mut world);
    assert_eq!(runtime.script_count(), 0);
    assert_eq!(world.get::<Transform>(key).unwrap().position[0], 1.0);
}

#[test]
fn caught_array_errors_must_not_replace_an_earlier_batch_or_publish_a_prefix() {
    let scripts = Scripts::new(&[(
        "update.lua",
        r#"
        local field = "core.transform.position"
        return {update = function(batch)
            batch:set_vec3(field, {1,2}, {3,4}, {5,6})
            assert(not pcall(function() batch:set_vec3(field, {11,12}, {13,"bad"}, {15,16}) end))
            assert(not pcall(function() batch:set_vec3(field, {21}, {23,24}, {25,26}) end))
        end}
    "#,
    )]);
    let mut runtime = ScriptRuntime::new(&scripts.0);
    let mut world = World::new();
    let a = world.spawn((Transform::default(), mount("update.lua")));
    let b = world.spawn((Transform::default(), mount("update.lua")));
    step(&mut runtime, &mut world);
    assert_eq!(world.get::<Transform>(a).unwrap().position, [1.0, 3.0, 5.0]);
    assert_eq!(world.get::<Transform>(b).unwrap().position, [2.0, 4.0, 6.0]);
}
