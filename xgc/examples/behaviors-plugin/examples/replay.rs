//! 从本机示例 DLL 取 C ABI 函数，以真实项目组件列作为回放的输入与输出。

#[path = "../metadata.rs"]
mod metadata;
#[path = "../sha256.rs"]
mod sha256;

use glam::{EulerRot, Quat};
use metadata::{Component, Hook, Plugin};
use serde::Deserialize;
use std::{collections::BTreeMap, error::Error, fs, mem::size_of, path::Path};
use xgc_base::plugin_abi::{
    validate_behavior_output, validate_descriptor, AbiError, BehaviorFn, BehaviorInputV1,
    BehaviorOutputV1, DescriptorFn, PluginDescriptorV1, DESCRIPTOR_SYMBOL, LOCAL_YXZ_DEGREES,
    MAX_FIELDS, MAX_STATE_BYTES, OK, WORLD_POSITION,
};
use xgc_base::EntityId;
use xgc_reflect::{Component as _, ComponentId, F32Component, F32Field, Value};
use xgc_world::{
    Command, ComponentData, EntityData, ProjectComponents, Transform, World, WorldData,
};

const FRAMES: [u32; 7] = [1, 30, 60, 90, 120, 150, 300];
const ROTATION_TOLERANCE: f32 = 3e-6;
const HEIGHT_TOLERANCE: f32 = 5e-5;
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

struct Instance<'a> {
    spec: &'a Component,
    entity: EntityId,
    state: [u8; MAX_STATE_BYTES],
    logs: Vec<String>,
}

impl<'a> Instance<'a> {
    fn new(spec: &'a Component, id: u64) -> Self {
        Self {
            spec,
            entity: EntityId::from_raw(id),
            state: [0; MAX_STATE_BYTES],
            logs: Vec::new(),
        }
    }

    fn command_data(&self) -> ComponentData {
        ComponentData {
            component: ComponentId(self.spec.id),
            fields: Vec::new(),
        }
    }

    fn field(&self, world: &World, name: &str) -> f32 {
        match world.get_field(self.entity, ComponentId(self.spec.id), name) {
            Some(Value::F64(value)) => value as f32,
            _ => panic!("缺少 {} 的真实 World 列字段 {name}", self.spec.name),
        }
    }

    fn set(&self, world: &mut World, field: &str, value: f64) {
        apply(
            world,
            vec![edit(
                self.entity,
                ComponentId(self.spec.id),
                field,
                Value::F64(value),
            )],
        );
    }

    fn pose(&self, world: &World) -> Transform {
        let key = world.key(self.entity).expect("实体必须还在 World 中");
        *world.get::<Transform>(key).expect("实体必须有变换")
    }

    fn entity_data(&self, pose: &Pose) -> EntityData {
        let mut data = EntityData::new(self.entity);
        data.components
            .push(ComponentData::from_component(&Transform {
                position: pose.position,
                rotation: pose.rotation,
                ..Default::default()
            }));
        data.components.push(self.command_data());
        data
    }

    fn call(&mut self, world: &mut World, behavior: BehaviorFn, hook: Hook, dt: f32) {
        let (reads, writes) = self.spec.behavior.hooks[&hook].masks();
        let mut fields = [0.0; MAX_FIELDS];
        for (target, field) in fields[..self.spec.fields.len()]
            .iter_mut()
            .zip(&self.spec.fields)
        {
            *target = self.field(world, &field.name);
        }
        // 两个旧端采样实体都是根节点，因此其世界平移就是局部平移。
        let pose = self.pose(world);
        let input = BehaviorInputV1 {
            struct_size: size_of::<BehaviorInputV1>() as u32,
            callback_id: self.spec.behavior.callback_id,
            hook: hook.number(),
            read_mask: reads,
            entity_id: self.entity.raw(),
            dt,
            field_count: self.spec.fields.len() as u32,
            state_len: self.spec.behavior.state_len,
            reserved: 0,
            fields,
            state: self.state,
            local_yxz_degrees: if reads & LOCAL_YXZ_DEGREES != 0 {
                to_yxz_degrees(pose.rotation)
            } else {
                [0.0; 3]
            },
            world_position: if reads & WORLD_POSITION != 0 {
                pose.position
            } else {
                [0.0; 3]
            },
        };
        let mut output = BehaviorOutputV1::default();
        let mut written = 0;
        // 本机示例 DLL 使用同一 ABI，指针均只在这次调用期间有效。
        let status = unsafe {
            behavior(
                &input,
                &mut output,
                size_of::<BehaviorOutputV1>() as u32,
                &mut written,
            )
        };
        let log = validate_behavior_output(
            &output,
            status,
            written,
            writes,
            self.spec.behavior.state_len,
        )
        .unwrap_or_else(|error| panic!("{} 钩子 {}：{error:?}", self.spec.name, hook.number()));
        assert_eq!(output.write_mask, writes, "示例未写入声明的变换");
        let mut commands = Vec::new();
        if output.write_mask & LOCAL_YXZ_DEGREES != 0 {
            let rotation = from_yxz_degrees(output.local_yxz_degrees)
                .to_array()
                .map(f64::from);
            commands.push(edit(
                self.entity,
                Transform::ID,
                "rotation",
                Value::Quat(rotation),
            ));
        }
        if output.write_mask & WORLD_POSITION != 0 {
            commands.push(edit(
                self.entity,
                Transform::ID,
                "position",
                Value::Vec3(output.world_position.map(f64::from)),
            ));
        }
        if !commands.is_empty() {
            apply(world, commands);
        }
        self.state = output.state;
        if !log.is_empty() {
            self.logs.push(log.to_owned());
        }
    }
}

fn edit(entity: EntityId, component: ComponentId, field: &str, value: Value) -> Command {
    Command::SetField {
        entity,
        component,
        field: field.to_owned(),
        value,
    }
}

fn apply(world: &mut World, commands: Vec<Command>) {
    let plan = world.plan(commands);
    world.apply(&plan).expect("示例命令必须原子提交");
}

fn to_yxz_degrees(rotation: [f32; 4]) -> [f32; 3] {
    let (y, x, z) = Quat::from_array(rotation).to_euler(EulerRot::YXZ);
    [x.to_degrees(), y.to_degrees(), z.to_degrees()]
}

fn from_yxz_degrees([x, y, z]: [f32; 3]) -> Quat {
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

fn catalog(plugin: &Plugin) -> ProjectComponents {
    ProjectComponents::new(plugin.components.iter().map(|component| {
        F32Component {
            id: ComponentId(component.id),
            name: component.name.clone(),
            summary: component.summary.clone(),
            fields: component
                .fields
                .iter()
                .map(|field| F32Field {
                    name: field.name.clone(),
                    default: field.default,
                    range: Some((field.range[0], field.range[1])),
                    step: Some(field.step),
                    unit: Some(field.unit.clone()),
                    doc: field.doc.clone(),
                })
                .collect(),
        }
    }))
    .expect("描述须可直接生成反射和 World 组件工厂")
}

fn init_world(catalog: &ProjectComponents, plugin: &Plugin, samples: &Samples) -> World {
    let mut world = catalog.create_world();
    let [spinner, bobber] = instances(plugin, samples);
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
    for instance in [spinner, bobber] {
        let schema = catalog
            .registry()
            .by_name(&instance.spec.name)
            .expect("组件已反射");
        assert_eq!(schema.id, instance.spec.id);
        assert_eq!(schema.fields.len(), instance.spec.fields.len());
        for (reflect, author) in schema.fields.iter().zip(&instance.spec.fields) {
            assert_eq!(reflect.name, author.name);
            assert_eq!(reflect.default, Value::F64(f64::from(author.default)));
            assert_eq!(
                instance.field(&world, &author.name).to_bits(),
                author.default.to_bits()
            );
        }
    }
    world
}

fn instances<'a>(plugin: &'a Plugin, samples: &Samples) -> [Instance<'a>; 2] {
    [
        ("behaviors.spinner", "RustSpinner"),
        ("behaviors.bobber", "RustBobber"),
    ]
    .map(|(name, label)| {
        let spec = plugin
            .components
            .iter()
            .find(|component| component.name == name)
            .expect("缺少示例组件");
        Instance::new(spec, samples.initial[label].id)
    })
}

fn load_example(dll: &Path, expected_digest: &[u8; 32]) -> Result<BehaviorFn, Box<dyn Error>> {
    use libloading::os::windows::Library;
    use windows_sys::Win32::System::LibraryLoader::LOAD_LIBRARY_SEARCH_SYSTEM32;

    // 路径是回放者显式指定的本机可信产物。摘要只复核描述身份，不授权可执行文件。
    let dll = fs::canonicalize(dll)?;
    let library = unsafe { Library::load_with_flags(dll, LOAD_LIBRARY_SEARCH_SYSTEM32) }?;
    // 行为指针在整个回放期间有效，进程结束前不卸载 DLL。
    let library = Box::leak(Box::new(library));
    let entry = unsafe { library.get::<DescriptorFn>(DESCRIPTOR_SYMBOL) }?;
    let mut descriptor = PluginDescriptorV1::default();
    let mut written = u32::MAX;
    let size = size_of::<PluginDescriptorV1>() as u32;
    let short = unsafe { entry(&mut descriptor, size - 1, &mut written) };
    assert_ne!(short, OK);
    assert_eq!(written, 0);
    assert_eq!(descriptor.header.struct_size, 0);
    let status = unsafe { entry(&mut descriptor, size, &mut written) };
    let behavior = validate_descriptor(&descriptor, status, written, expected_digest)
        .expect("DLL 没有返回与 plugin.json 匹配的 V1 描述符");
    let mut altered_digest = *expected_digest;
    altered_digest[0] ^= 1;
    assert!(matches!(
        validate_descriptor(&descriptor, status, written, &altered_digest),
        Err(AbiError::MetadataDigest)
    ));
    Ok(behavior)
}

fn old_checkpoints(
    catalog: &ProjectComponents,
    plugin: &Plugin,
    behavior: BehaviorFn,
    samples: &Samples,
    report: bool,
) -> Vec<u64> {
    let mut world = init_world(catalog, plugin, samples);
    let [mut spinner, mut bobber] = instances(plugin, samples);
    bobber.call(&mut world, behavior, Hook::Start, 0.0);
    let mut hashes = vec![world.state_hash()];
    for step in 1..=FRAMES[FRAMES.len() - 1] {
        spinner.call(&mut world, behavior, Hook::Update, samples.dt);
        bobber.call(&mut world, behavior, Hook::Update, samples.dt);
        hashes.push(world.state_hash());
        if let Some(reference) = samples.checkpoints.get(&step) {
            let position = bobber.pose(&world).position;
            let rotation_error =
                quat_error(spinner.pose(&world).rotation, reference.spinner_rotation);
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
    let state_before_destroy = bobber.state;
    bobber.call(&mut world, behavior, Hook::Destroy, 0.0);
    assert_eq!(bobber.state, state_before_destroy);
    assert!(spinner.logs.is_empty());
    assert_eq!(bobber.logs, [START_LOG, DESTROY_LOG]);
    hashes
}

fn move_to(world: &mut World, instance: &Instance<'_>, position: [f32; 3]) {
    apply(
        world,
        vec![edit(
            instance.entity,
            Transform::ID,
            "position",
            Value::Vec3(position.map(f64::from)),
        )],
    );
}

fn expanded_boundaries(
    catalog: &ProjectComponents,
    plugin: &Plugin,
    behavior: BehaviorFn,
    samples: &Samples,
) {
    let mut world = init_world(catalog, plugin, samples);
    let [mut spinner, mut bobber] = instances(plugin, samples);
    spinner.set(&mut world, "speed", -30.0);
    let rotation = from_yxz_degrees([21.5, 37.0, -18.25])
        .to_array()
        .map(f64::from);
    apply(
        &mut world,
        vec![edit(
            spinner.entity,
            Transform::ID,
            "rotation",
            Value::Quat(rotation),
        )],
    );
    spinner.call(&mut world, behavior, Hook::Update, 0.125);
    let expected = from_yxz_degrees([21.5, 33.25, -18.25]);
    assert!(quat_error(spinner.pose(&world).rotation, expected.to_array()) <= ROTATION_TOLERANCE);

    bobber.set(&mut world, "amplitude", 0.25);
    bobber.set(&mut world, "hz", 1.0);
    move_to(&mut world, &bobber, [10.0, 4.0, -20.0]);
    bobber.call(&mut world, behavior, Hook::Start, 0.0);
    for (moved, height) in [([11.0, 99.0, -17.0], 4.25), ([-7.5, -5.0, 28.0], 4.0)] {
        move_to(&mut world, &bobber, moved);
        bobber.call(&mut world, behavior, Hook::Update, 0.25);
        let pos = bobber.pose(&world).position;
        assert_xz(pos, moved);
        close(pos[1], height);
    }
    bobber.call(&mut world, behavior, Hook::Destroy, 0.0);
    assert_eq!(bobber.logs, [START_LOG, DESTROY_LOG]);

    // 重新挂载组件，实体未删除，旧实例的起始高度和计时都不能漏到下一次。
    let entity = bobber.entity;
    let component = ComponentId(bobber.spec.id);
    apply(
        &mut world,
        vec![
            Command::RemoveComponent { entity, component },
            Command::AddComponent {
                entity,
                component: bobber.command_data(),
            },
        ],
    );
    let mut replacement = Instance::new(bobber.spec, entity.raw());
    replacement.set(&mut world, "amplitude", 0.25);
    replacement.set(&mut world, "hz", 1.0);
    move_to(&mut world, &replacement, [-4.0, -3.0, 9.0]);
    replacement.call(&mut world, behavior, Hook::Start, 0.0);
    let moved = [-2.0, 30.0, 2.0];
    move_to(&mut world, &replacement, moved);
    replacement.call(&mut world, behavior, Hook::Update, 0.25);
    let pos = replacement.pose(&world).position;
    assert_xz(pos, moved);
    close(pos[1], -2.75);
    replacement.call(&mut world, behavior, Hook::Destroy, 0.0);
    assert_eq!(replacement.logs, [START_LOG, DESTROY_LOG]);
    println!("字段覆盖、其余欧拉轴、世界 X/Z、同实体重新挂载和生命周期日志通过");
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [dll, metadata] = args.as_slice() else {
        return Err("用法：replay <本次构建的 xgc_behaviors_demo.dll> <plugin.json>".into());
    };
    let bytes = fs::read(metadata)?;
    assert!(bytes.len() <= 64 * 1024, "描述文件超出 64 KiB");
    let plugin: Plugin = serde_json::from_slice(&bytes)?;
    assert_eq!(plugin.format_version, 1);
    assert_eq!(plugin.plugin_id, "behaviors-demo");
    let catalog = catalog(&plugin);
    let behavior = load_example(Path::new(dll), &sha256::digest(&bytes))?;
    let samples: Samples = serde_json::from_str(include_str!("../fixtures/old-checkpoints.json"))?;
    assert_eq!(
        samples.checkpoints.keys().copied().collect::<Vec<_>>(),
        FRAMES
    );
    assert_eq!(samples.dt, 1.0 / 60.0);
    let hashes = old_checkpoints(&catalog, &plugin, behavior, &samples, true);
    assert_eq!(
        hashes,
        old_checkpoints(&catalog, &plugin, behavior, &samples, false)
    );
    println!(
        "两次 DLL 回放的 {} 个世界摘要一致，末步 {:016x}",
        hashes.len(),
        hashes.last().unwrap()
    );
    expanded_boundaries(&catalog, &plugin, behavior, &samples);
    Ok(())
}
