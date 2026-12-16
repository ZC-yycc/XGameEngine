//! 旧脚本键鼠输入 API：按键 / 鼠标状态与边沿从宿主采样进入 Lua。
//!
//! 未接入宿主输入时，键鼠名必须能安全查询并返回 false，而不是把名字解析
//! 失败抛给脚本；未知键名同样静默返回 false。

use std::path::{Path, PathBuf};

use xgc_script::ScriptRuntime;
use xgc_world::{Animator, Script, World};

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xgc_lua_input_{label}_{}_{}",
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
    std::fs::write(dir.join("test.lua"), body).unwrap();
}

#[test]
fn input_api_without_a_host_reports_released_keys_and_buttons() {
    let dir = temp_dir("idle");
    write_script(
        &dir,
        r#"
function start(ctx)
    if key_down(ctx, "w") or key_pressed(ctx, "w") then
        set_anim_speed(ctx, 3)
    else
        set_anim_speed(ctx, 7)
    end
    if mouse_down(ctx, "left") or mouse_pressed(ctx, "left") then
        set_anim_speed(ctx, 5)
    end
    if key_down(ctx, "not-a-real-key") or mouse_down(ctx, "not-a-button") then
        set_anim_speed(ctx, 9)
    end
end
"#,
    );
    let mut world = World::new();
    world.spawn((
        Animator {
            speed: 1.0,
            ..Default::default()
        },
        Script {
            paths: vec!["test.lua".into()],
        },
    ));
    let mut runtime = ScriptRuntime::new(&dir);
    runtime.run_frame(&mut world, 1.0 / 60.0);
    let error = runtime.take_error();
    assert!(error.is_none(), "{error:?}");
    let key = world.entity_keys().next().unwrap().1;
    assert_eq!(world.get::<Animator>(key).unwrap().speed, 7.0);
}

#[test]
fn raw_input_snapshot_supplies_keys_edges_and_pointer() {
    let dir = temp_dir("snapshot");
    write_script(
        &dir,
        r#"
function update(ctx)
    local pos = mouse_pos(ctx)
    local scroll = scroll(ctx)
    set_local_pos(ctx, pos.x, pos.y, scroll.y)
    local speed = 0
    if key_down(ctx, "W") then speed = speed + 1 end
    if key_down(ctx, "arrow up") then speed = speed + 2 end
    if key_pressed(ctx, "Space") then speed = speed + 4 end
    if mouse_down(ctx, "left") then speed = speed + 8 end
    if mouse_pressed(ctx, "RMB") then speed = speed + 16 end
    set_anim_speed(ctx, speed)
end
"#,
    );
    let mut world = World::new();
    world.spawn((
        Animator {
            speed: 1.0,
            ..Default::default()
        },
        xgc_world::Transform::default(),
        Script {
            paths: vec!["test.lua".into()],
        },
    ));
    let mut runtime = ScriptRuntime::new(&dir);
    runtime.set_raw_input(xgc_script::RawInput {
        keys: vec!["KeyW".into(), "ArrowUp".into()],
        key_presses: vec!["Space".into()],
        mouse_buttons: vec!["Left".into()],
        mouse_presses: vec!["Right".into()],
        mouse_pos: [12.5, 34.0],
        mouse_delta: [1.5, -2.0],
        scroll: [0.0, 3.0],
    });
    runtime.run_frame(&mut world, 1.0 / 60.0);
    let error = runtime.take_error();
    assert!(error.is_none(), "{error:?}");
    let key = world.entity_keys().next().unwrap().1;
    assert_eq!(
        world.get::<Animator>(key).unwrap().speed,
        1.0 + 2.0 + 4.0 + 8.0 + 16.0
    );
    let transform = world.get::<xgc_world::Transform>(key).unwrap();
    assert_eq!(transform.position, [12.5, 34.0, 3.0]);
}
