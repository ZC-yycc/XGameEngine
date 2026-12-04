//! 旧相机 API 的挂载回归：从 Lua 真正调用，经帧内视图和 World 计划提交。

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use glam::{Quat, Vec3};
use xgc_script::ScriptRuntime;
use xgc_world::{Camera, GlobalTransform, Name, Parent, Script, Transform, World};

struct ScriptRoot(PathBuf);

impl ScriptRoot {
    fn new(sources: &[(&str, &str)]) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("xgc_camera_{}_{nonce}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        for &(name, source) in sources {
            std::fs::write(path.join(name), source).unwrap();
        }
        Self(path)
    }

    fn run(&self, world: &mut World) -> Option<String> {
        let mut runtime = ScriptRuntime::new(&self.0);
        runtime.run_frame(world, 1.0 / 60.0);
        runtime.take_error()
    }
}

impl Drop for ScriptRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn name(value: &str) -> Name {
    Name {
        value: value.to_owned(),
    }
}

fn scripts(paths: &[&str]) -> Script {
    Script {
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
    }
}

#[test]
fn camera_switch_selects_the_smallest_renderable_id_and_reads_pending_writes() {
    let root = ScriptRoot::new(&[(
        "switch.lua",
        r#"
function update(ctx)
    local primary = entity_id(ctx, 'primary')
    local backup = entity_id(ctx, 'backup')
    local incomplete = entity_id(ctx, 'incomplete')
    assert(active_camera(ctx) == primary, '按持久 ID 选择有世界变换的活动相机')
    assert(camera_fov(ctx, primary) == 52 and camera_fov(ctx, incomplete) == 73)
    set_active_camera(ctx, incomplete)
    assert(active_camera(ctx) == primary, '无世界变换的目标不能清除当前活动相机')
    set_active_camera(ctx, backup)
    assert(active_camera(ctx) == backup, '切换当钩子可见且排他')
    xgc.set(backup, 'render.camera', 'active', false)
    assert(active_camera(ctx) == 0, '所有相机停用时沿用渲染器的空候选')
    set_active_camera(ctx, backup)
    set_camera_fov(ctx, backup, 500)
    assert(camera_fov(ctx, backup) == 179)
    set_camera_fov(ctx, backup, 0/0)
    set_camera_fov(ctx, backup, math.huge)
    assert(camera_fov(ctx, backup) == 179)
    xgc.set(backup, 'render.camera', 'fov_y_deg', 43.0)
    assert(camera_fov(ctx, backup) == 43, '通用字段命令也更新帧内相机值')
    set_camera_fov(ctx, backup, -500)
    assert(camera_fov(ctx, backup) == 1)
end
"#,
    )]);
    let mut world = World::new();
    world.spawn((scripts(&["switch.lua"]),));
    let incomplete = world.spawn((
        name("incomplete"),
        Camera {
            fov_y_deg: 73.0,
            ..Default::default()
        },
    ));
    // 备机 archetype 先出现，遍历到它的顺序和它的持久 ID 顺序相反。
    let disabled = world.spawn((
        name("disabled"),
        Camera {
            active: false,
            ..Default::default()
        },
        GlobalTransform::default(),
    ));
    let primary = world.spawn((
        name("primary"),
        Camera {
            fov_y_deg: 52.0,
            ..Default::default()
        },
        GlobalTransform::default(),
        Transform::default(),
    ));
    // 超过 Lua 浮点精确整数范围，确保 API 用 Lua 的整数实体身份。
    world.reserve_entity_ids(9_007_199_254_740_989);
    let backup = world.spawn((
        name("backup"),
        Camera::default(),
        GlobalTransform::default(),
    ));
    assert_eq!(world.entity(backup).unwrap().raw(), 9_007_199_254_740_993);
    assert_eq!(root.run(&mut world), None);
    for key in [incomplete, disabled, primary] {
        assert!(!world.get::<Camera>(key).unwrap().active);
    }
    let camera = world.get::<Camera>(backup).unwrap();
    assert!(camera.active);
    assert_eq!(camera.fov_y_deg, 1.0);
}

#[test]
fn invalid_camera_targets_preserve_the_world() {
    let root = ScriptRoot::new(&[(
        "invalid.lua",
        r#"
function update(ctx)
    local nonspatial = entity_id(ctx, 'nonspatial')
    assert(active_camera(ctx) == 0)
    for _, target in ipairs({entity_id(ctx, 'missing'), nonspatial, 99, -1}) do
        assert(camera_fov(ctx, target) == nil)
        set_camera_fov(ctx, target, 50)
        set_active_camera(ctx, target)
        look_at_entity(ctx, target)
    end
    look_at_entity(ctx, self_id(ctx))
end
"#,
    )]);
    let mut world = World::new();
    // 原生世界允许 ID 0；旧脚本里查找失败得到的 0 仍不能指向它。
    world.spawn((
        Camera {
            active: false,
            ..Default::default()
        },
        GlobalTransform::default(),
        Transform::default(),
    ));
    world.spawn((
        Transform {
            position: [1.0, 2.0, 3.0],
            rotation: Quat::from_rotation_x(0.5).to_array(),
            ..Default::default()
        },
        scripts(&["invalid.lua"]),
    ));
    world.spawn((name("nonspatial"),));
    let before = world.world_data();
    assert_eq!(root.run(&mut world), None);
    assert_eq!(world.world_data(), before);
}

#[test]
fn failed_mount_restores_pending_camera_values_and_discards_its_commands() {
    let root = ScriptRoot::new(&[
        (
            "before.lua",
            "set_camera_fov(nil, entity_id(nil, 'initial'), 42)",
        ),
        (
            "bad.lua",
            r#"
local initial = entity_id(nil, 'initial')
local backup = entity_id(nil, 'backup')
set_active_camera(nil, backup)
set_camera_fov(nil, initial, 15)
set_camera_fov(nil, initial, 16)
assert(active_camera(nil) == backup and camera_fov(nil, initial) == 16)
error('camera initialization failed')
"#,
        ),
        (
            "after.lua",
            r#"
function update(ctx)
    local initial = entity_id(ctx, 'initial')
    assert(active_camera(ctx) == initial and camera_fov(ctx, initial) == 42)
    xgc.set(self_id(ctx), 'core.name', 'value', 'observed rollback')
end
"#,
        ),
    ]);
    let mut world = World::new();
    let host = world.spawn((
        name("host"),
        scripts(&["before.lua", "bad.lua", "after.lua"]),
    ));
    let first = world.spawn((
        name("initial"),
        Camera::default(),
        GlobalTransform::default(),
    ));
    let backup = world.spawn((
        name("backup"),
        Camera {
            active: false,
            ..Default::default()
        },
        GlobalTransform::default(),
    ));
    let error = root.run(&mut world).expect("坏挂载须报告错误");
    assert!(error.contains("camera initialization failed"), "{error}");
    assert_eq!(world.get::<Name>(host).unwrap().value, "observed rollback");
    let first = world.get::<Camera>(first).unwrap();
    assert!(first.active);
    assert_eq!(first.fov_y_deg, 42.0);
    assert!(!world.get::<Camera>(backup).unwrap().active);
}

#[test]
fn look_at_entity_reads_the_current_target_and_camera_parent_chains() {
    let root = ScriptRoot::new(&[(
        "aim.lua",
        r#"
function update(ctx)
    local target = entity_id(ctx, 'target')
    xgc.set(entity_id(ctx, 'target root'), 'core.transform', 'position', {x=12,y=-2,z=6})
    xgc.set(target, 'core.transform', 'position', {x=1,y=2,z=1})
    set_pos(ctx, 6, 4, -2)
    look_at_entity(ctx, target)
end
"#,
    )]);
    let mut world = World::new();
    let camera_parent = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let camera_parent_key = world.spawn((Transform {
        position: [2.0, 1.0, -3.0],
        rotation: camera_parent.to_array(),
        scale: [2.0; 3],
    },));
    let camera = world.spawn((
        Transform {
            position: [1.0, 2.0, 3.0],
            ..Default::default()
        },
        Parent {
            entity: world.entity(camera_parent_key).unwrap(),
        },
        Camera::default(),
        scripts(&["aim.lua"]),
    ));
    let target_root = world.spawn((
        name("target root"),
        Transform {
            position: [10.0, 0.0, -1.0],
            rotation: Quat::from_rotation_z(std::f32::consts::FRAC_PI_2).to_array(),
            scale: [2.0, 1.0, 3.0],
        },
    ));
    let target_pivot = world.spawn((
        Transform {
            position: [0.0, 3.0, 1.0],
            ..Default::default()
        },
        Parent {
            entity: world.entity(target_root).unwrap(),
        },
    ));
    world.spawn((
        name("target"),
        Transform {
            position: [3.0, 1.0, 2.0],
            ..Default::default()
        },
        Parent {
            entity: world.entity(target_pivot).unwrap(),
        },
    ));
    assert_eq!(root.run(&mut world), None);
    let local = world.get::<Transform>(camera).unwrap();
    let eye = Vec3::new(2.0, 1.0, -3.0) + camera_parent * (Vec3::from(local.position) * 2.0);
    assert!((eye - Vec3::new(6.0, 4.0, -2.0)).length() < 1e-5);
    let forward = camera_parent * (Quat::from_array(local.rotation) * Vec3::NEG_Z);
    let expected = (Vec3::new(7.0, 0.0, 12.0) - eye).normalize();
    assert!(
        (forward - expected).length() < 1e-5,
        "{forward:?}, {expected:?}"
    );
}
