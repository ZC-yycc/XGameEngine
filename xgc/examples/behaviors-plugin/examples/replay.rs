//! 用共用脚本帧宿主回放本机构建的可信 DLL。样例只负责构造夹具与核对结果。

use glam::{DMat4, DQuat, DVec3, EulerRot, Quat};
use serde::Deserialize;
use std::{cell::RefCell, collections::BTreeMap, error::Error, ffi::OsStr, fs, path::Path, rc::Rc};
use xgc_base::{plugin_metadata::Hook, EntityId};
use xgc_host::{
    asset_paths,
    native::{NativeLog, NativePlugins, PluginInput},
    ScriptedRunner,
};
use xgc_sim::Simulation;
use xgc_world::{
    Command, Component, ComponentData, ComponentId, EntityData, Name, Parent, Script, Transform,
    Value, World, WorldData,
};

const FRAMES: [u32; 7] = [1, 30, 60, 90, 120, 150, 300];
const ROTATION_TOLERANCE: f32 = 3e-6;
const HEIGHT_TOLERANCE: f32 = 5e-5;
const SPINNER: &str = "behaviors.spinner";
const BOBBER: &str = "behaviors.bobber";
const START_LOG: &str = "Bobber 已接管这个实体的 Y 轴";
const DESTROY_LOG: &str = "Bobber 交还了这个实体";

#[derive(Deserialize)]
struct Samples {
    dt: f32,
    initial: BTreeMap<String, Pose>,
    checkpoints: BTreeMap<u32, Checkpoint>,
}

#[derive(Deserialize)]
struct Pose {
    id: u64,
    position: [f32; 3],
    rotation: [f32; 4],
}

#[derive(Deserialize)]
struct Checkpoint {
    spinner_rotation: [f32; 4],
    bobber_position: [f32; 3],
}

#[derive(Clone, Copy)]
struct Actor {
    entity: EntityId,
    component: ComponentId,
}

impl Actor {
    fn component_data(self) -> ComponentData {
        ComponentData {
            component: self.component,
            fields: Vec::new(),
        }
    }

    fn entity_data(self, pose: &Pose) -> EntityData {
        let mut data = transform_entity(
            self.entity,
            Transform {
                position: pose.position,
                rotation: pose.rotation,
                ..Default::default()
            },
        );
        data.components.push(self.component_data());
        data
    }

    fn set(self, field: &str, value: f64) -> Command {
        edit(self.entity, self.component, field, Value::F64(value))
    }
}

struct HookLog {
    entity: EntityId,
    component: String,
    hook: Hook,
    message: String,
}

type Logs = Rc<RefCell<Vec<HookLog>>>;

fn runner(world: World, dt: f32, root: Option<&Path>) -> ScriptedRunner {
    ScriptedRunner::with_simulation(Simulation::with_fixed_dt(world, dt), asset_paths(root, &[])).0
}

fn enable_native(runner: &mut ScriptedRunner, plugins: &NativePlugins) -> Logs {
    let logs = Logs::default();
    let sink = Rc::clone(&logs);
    runner
        .set_native_plugins(plugins, move |event: NativeLog<'_>| {
            sink.borrow_mut().push(HookLog {
                entity: event.entity,
                component: event.component.to_owned(),
                hook: event.hook,
                message: event.message.to_owned(),
            });
        })
        .expect("World 必须使用已授权插件的组件目录");
    logs
}

fn assert_bobber_logs(logs: &Logs, bobber: Actor, hooks: &[Hook]) {
    let logs = logs.borrow();
    assert_eq!(logs.len(), hooks.len());
    for (log, hook) in logs.iter().zip(hooks) {
        assert_eq!(log.entity, bobber.entity);
        assert_eq!(log.component, BOBBER);
        assert_eq!(log.hook, *hook);
        assert_eq!(
            log.message,
            match hook {
                Hook::Start => START_LOG,
                Hook::Destroy => DESTROY_LOG,
                Hook::Update => panic!("Bobber 的 update 不写日志"),
            }
        );
    }
}

fn transform_entity(entity: EntityId, transform: Transform) -> EntityData {
    let mut data = EntityData::new(entity);
    data.components
        .push(ComponentData::from_component(&transform));
    data
}

fn edit(entity: EntityId, component: ComponentId, field: &str, value: Value) -> Command {
    Command::SetField {
        entity,
        component,
        field: field.to_owned(),
        value,
    }
}

fn move_to(entity: EntityId, position: [f32; 3]) -> Command {
    edit(
        entity,
        Transform::ID,
        "position",
        Value::Vec3(position.map(f64::from)),
    )
}

fn pose(world: &World, entity: EntityId) -> Transform {
    let key = world.key(entity).expect("实体必须还在 World 中");
    *world.get::<Transform>(key).expect("实体必须有变换")
}

// 独立计算期望四元数，不能让样例和宿主共用同一错误的欧拉轴顺序。
fn yxz([x, y, z]: [f32; 3]) -> Quat {
    Quat::from_euler(
        EulerRot::YXZ,
        y.to_radians(),
        x.to_radians(),
        z.to_radians(),
    )
}

fn quat_error(got: [f32; 4], expected: [f32; 4]) -> f32 {
    let error_for = |sign: f32| {
        got.into_iter()
            .zip(expected)
            .map(|(actual, reference)| (actual - sign * reference).abs())
            .fold(0.0, f32::max)
    };
    assert!(got.into_iter().all(f32::is_finite));
    error_for(1.0).min(error_for(-1.0))
}

fn close(got: f32, expected: f32) {
    assert!(
        (got - expected).abs() <= HEIGHT_TOLERANCE,
        "实测 {got}，要求 {expected} ± {HEIGHT_TOLERANCE}"
    );
}

fn assert_xz(got: [f32; 3], expected: [f32; 3]) {
    for axis in [0, 2] {
        assert_eq!(
            got[axis].to_bits(),
            expected[axis].to_bits(),
            "世界轴 {axis} 被修改"
        );
    }
}

fn actors(plugins: &NativePlugins, samples: &Samples) -> [Actor; 2] {
    [(SPINNER, "RustSpinner"), (BOBBER, "RustBobber")].map(|(name, label)| Actor {
        entity: EntityId::from_raw(samples.initial[label].id),
        component: ComponentId(
            plugins
                .components()
                .registry()
                .by_name(name)
                .expect("缺少示例组件")
                .id,
        ),
    })
}

fn init_world(plugins: &NativePlugins, [spinner, bobber]: [Actor; 2], samples: &Samples) -> World {
    let mut world = plugins.components().create_world();
    world
        .restore_world_data(&WorldData {
            next_id: 4,
            entities: vec![
                spinner.entity_data(&samples.initial["RustSpinner"]),
                bobber.entity_data(&samples.initial["RustBobber"]),
            ],
            ..Default::default()
        })
        .expect("用声明的默认组件恢复测试世界");
    for (actor, name) in [(spinner, SPINNER), (bobber, BOBBER)] {
        let schema = plugins.components().registry().by_name(name).unwrap();
        for field in &schema.fields {
            assert_eq!(
                world.get_field(actor.entity, actor.component, &field.name),
                Some(field.default.clone())
            );
        }
    }
    world
}

fn inert_spinner(plugins: &NativePlugins, actors: [Actor; 2], samples: &Samples) {
    let [spinner, _] = actors;
    let world = init_world(plugins, actors, samples);
    let mut runner = runner(world, samples.dt, None);
    runner.step().expect("未启用原生插件也能固定步进");
    let actual = pose(runner.world(), spinner.entity).rotation;
    assert_eq!(actual, samples.initial["RustSpinner"].rotation);
    assert!(quat_error(actual, samples.checkpoints[&1].spinner_rotation) > ROTATION_TOLERANCE);
}

fn old_checkpoints(
    plugins: &NativePlugins,
    actors: [Actor; 2],
    samples: &Samples,
    report: bool,
) -> Vec<u64> {
    let [spinner, bobber] = actors;
    let mut runner = runner(init_world(plugins, actors, samples), samples.dt, None);
    let logs = enable_native(&mut runner, plugins);
    assert_bobber_logs(&logs, bobber, &[]);
    let mut hashes = vec![runner.world().state_hash()];
    for step in 1..=FRAMES[FRAMES.len() - 1] {
        assert_eq!(
            runner.step().expect("执行原生行为固定步"),
            u64::from(step - 1)
        );
        let world = runner.world();
        hashes.push(world.state_hash());
        if let Some(reference) = samples.checkpoints.get(&step) {
            let position = pose(world, bobber.entity).position;
            let rotation_error = quat_error(
                pose(world, spinner.entity).rotation,
                reference.spinner_rotation,
            );
            let height_error = (position[1] - reference.bobber_position[1]).abs();
            assert!(
                rotation_error <= ROTATION_TOLERANCE,
                "步 {step}: quat {rotation_error:e}"
            );
            assert!(
                height_error <= HEIGHT_TOLERANCE,
                "步 {step}: Y {height_error:e}"
            );
            assert_xz(position, reference.bobber_position);
            if report {
                println!("步 {step:3} | Spinner 四元数误差 {rotation_error:.3e} | Bobber Y 误差 {height_error:.3e} m");
            }
        }
    }
    assert_bobber_logs(&logs, bobber, &[Hook::Start]);
    let (world, _) = runner.into_parts();
    assert_eq!(&world.state_hash(), hashes.last().unwrap());
    assert_bobber_logs(&logs, bobber, &[Hook::Start, Hook::Destroy]);
    hashes
}

fn expanded_boundaries(plugins: &NativePlugins, actors: [Actor; 2], samples: &Samples) {
    let [spinner, bobber] = actors;
    let entity = bobber.entity;
    let mut runner = runner(init_world(plugins, actors, samples), 0.25, None);
    let logs = enable_native(&mut runner, plugins);
    let rotation = yxz([21.5, 37.0, -18.25]).to_array().map(f64::from);
    let initial = [10.0, 4.0, -20.0];
    runner
        .apply_commands(vec![
            spinner.set("speed", -30.0),
            edit(
                spinner.entity,
                Transform::ID,
                "rotation",
                Value::Quat(rotation),
            ),
            bobber.set("amplitude", 0.25),
            bobber.set("hz", 1.0),
            move_to(entity, initial),
        ])
        .unwrap();
    runner.step().unwrap();
    let expected = yxz([21.5, 29.5, -18.25]).to_array();
    assert!(
        quat_error(pose(runner.world(), spinner.entity).rotation, expected) <= ROTATION_TOLERANCE
    );
    let pos = pose(runner.world(), entity).position;
    assert_xz(pos, initial);
    close(pos[1], 4.25);
    assert_bobber_logs(&logs, bobber, &[Hook::Start]);

    let old_key = runner.world().key(entity).unwrap();
    runner
        .apply_commands(vec![Command::AddComponent {
            entity,
            component: ComponentData::from_component(&Name::default()),
        }])
        .unwrap();
    assert_ne!(runner.world().key(entity).unwrap(), old_key);
    for (moved, height) in [([11.0, 99.0, -17.0], 4.0), ([-7.5, -5.0, 28.0], 3.75)] {
        runner.apply_commands(vec![move_to(entity, moved)]).unwrap();
        runner.step().unwrap();
        let pos = pose(runner.world(), entity).position;
        assert_xz(pos, moved);
        close(pos[1], height);
        assert_bobber_logs(&logs, bobber, &[Hook::Start]);
    }

    // 同一事务内重挂载时组件仍在，下一步应先卸载旧实例再从新高度启动。
    let initial = [-4.0, -3.0, 9.0];
    runner
        .apply_commands(vec![
            Command::RemoveComponent {
                entity,
                component: bobber.component,
            },
            Command::AddComponent {
                entity,
                component: bobber.component_data(),
            },
            bobber.set("amplitude", 0.25),
            bobber.set("hz", 1.0),
            move_to(entity, initial),
        ])
        .unwrap();
    assert_bobber_logs(&logs, bobber, &[Hook::Start]);
    runner.step().unwrap();
    let pos = pose(runner.world(), entity).position;
    assert_xz(pos, initial);
    close(pos[1], -2.75);
    assert_bobber_logs(&logs, bobber, &[Hook::Start, Hook::Destroy, Hook::Start]);
    drop(runner);
    assert_bobber_logs(
        &logs,
        bobber,
        &[Hook::Start, Hook::Destroy, Hook::Start, Hook::Destroy],
    );
    println!("字段覆盖、其余欧拉轴、世界 X/Z、同实体重新挂载和生命周期日志通过");
}

fn matrix(transform: Transform) -> DMat4 {
    DMat4::from_scale_rotation_translation(
        DVec3::from_array(transform.scale.map(f64::from)),
        DQuat::from_array(transform.rotation.map(f64::from)).normalize(),
        DVec3::from_array(transform.position.map(f64::from)),
    )
}

fn affine_after_lua(plugins: &NativePlugins, actors: [Actor; 2], samples: &Samples) {
    let [_, bobber] = actors;
    let root = Transform {
        position: [5.0, 3.0, -2.0],
        rotation: yxz([22.0, -39.0, 13.0]).to_array(),
        scale: [2.0, 1.5, 0.75],
    };
    let middle = Transform {
        position: [-4.0, 1.0, 7.0],
        rotation: yxz([-27.0, 16.0, 32.0]).to_array(),
        scale: [0.5, 3.0, -2.0],
    };
    let root_id = EntityId::from_raw(4);
    let middle_id = EntityId::from_raw(5);
    let mut world = init_world(plugins, actors, samples);
    let mut data = world.world_data();
    data.next_id = 6;
    let bobber_data = data
        .entities
        .iter_mut()
        .find(|row| row.id == bobber.entity)
        .unwrap();
    bobber_data.components.extend([
        ComponentData::from_component(&Parent { entity: middle_id }),
        ComponentData::from_component(&Script {
            paths: vec!["host-order.lua".into()],
        }),
    ]);
    let mut middle_data = transform_entity(middle_id, middle);
    middle_data
        .components
        .push(ComponentData::from_component(&Parent { entity: root_id }));
    data.entities
        .extend([transform_entity(root_id, root), middle_data]);
    world.restore_world_data(&data).unwrap();

    // 从两个含非均匀缩放的旋转矩阵直接构造独立真值，不用宿主的父链辅助函数。
    let parents = matrix(root) * matrix(middle);
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    let mut runner = runner(world, 0.25, Some(&fixtures));
    let logs = enable_native(&mut runner, plugins);
    runner
        .apply_commands(vec![bobber.set("amplitude", 0.25), bobber.set("hz", 1.0)])
        .unwrap();
    for expected in [[-1.0, 8.25, 3.0], [0.0, 8.0, 2.0]] {
        runner.step().unwrap();
        let local = pose(runner.world(), bobber.entity).position;
        let actual = parents.transform_point3(DVec3::from_array(local.map(f64::from)));
        for (got, target) in actual.to_array().into_iter().zip(expected) {
            close(got as f32, target);
        }
    }
    drop(runner);
    assert_bobber_logs(&logs, bobber, &[Hook::Start, Hook::Destroy]);
    println!("Lua 固定钩子先提交，Bobber 按完整父链仿射读写世界位置");
}

fn parse_sha256(digest: &OsStr) -> Result<[u8; 32], &'static str> {
    let hex = digest
        .to_str()
        .filter(|text| text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or("预期 DLL SHA-256 必须是 64 位十六进制文本")?;
    let mut result = [0; 32];
    for (index, byte) in result.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).unwrap();
    }
    Ok(result)
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [dll, metadata, sha256] = args.as_slice() else {
        return Err(
            "用法：replay <本次构建的 xgc_behaviors_demo.dll> <plugin.json> <预期 DLL SHA-256>"
                .into(),
        );
    };
    let digest = parse_sha256(sha256)?;
    let bytes = fs::read(metadata)?;
    // SAFETY: 回放者显式授权本机可信构建产物，并从构建收据提供预期 DLL 摘要。
    let plugins = unsafe {
        NativePlugins::load_trusted(&[PluginInput {
            library: Path::new(dll),
            library_sha256: digest,
            metadata: &bytes,
            verified_library: None,
        }])?
    };
    let samples: Samples = serde_json::from_str(include_str!("../fixtures/old-checkpoints.json"))?;
    assert_eq!(
        samples.checkpoints.keys().copied().collect::<Vec<_>>(),
        FRAMES
    );
    assert_eq!(samples.dt, 1.0 / 60.0);
    let actors = actors(&plugins, &samples);
    inert_spinner(&plugins, actors, &samples);
    let hashes = old_checkpoints(&plugins, actors, &samples, true);
    assert_eq!(hashes.len(), 301);
    assert_eq!(hashes, old_checkpoints(&plugins, actors, &samples, false));
    println!(
        "两次 DLL 回放的 {} 个世界摘要一致，末步 {:016x}",
        hashes.len(),
        hashes.last().unwrap()
    );
    expanded_boundaries(&plugins, actors, &samples);
    affine_after_lua(&plugins, actors, &samples);
    Ok(())
}
