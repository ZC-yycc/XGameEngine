//! 用真实固定步和可信的进程内 ABI 回调，校验宿主的提交和生命周期边界。

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::mem::size_of;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use xgc_base::plugin_abi::{
    BehaviorInputV1, BehaviorOutputV1, HOOK_DESTROY, HOOK_START, HOOK_UPDATE, LOCAL_YXZ_DEGREES,
    MAX_LOG_BYTES, OK, WORLD_POSITION,
};
use xgc_base::plugin_metadata::{parse_plugin_metadata, Hook};
use xgc_base::{scene_catalog::SceneCatalog, EntityId};

use xgc_world::{
    Command, ComponentData, ComponentId, EntityData, GlobalTransform, Name, Parent,
    ProjectComponents, Script, Transform, Value, World, WorldData,
};

use super::{NativeLog, NativePlugins, Program};
use crate::{asset_paths, ScriptedRunner};

const ROOT: EntityId = EntityId::from_raw(1);
const FIRST: EntityId = EntityId::from_raw(2);
const SECOND: EntityId = EntityId::from_raw(3);
const A: ComponentId = ComponentId(0x8f00_4101);
const B: ComponentId = ComponentId(0x8f00_4102);
const A_NAME: &str = "fixture.native_a";
const B_NAME: &str = "fixture.native_b";
const BAD_MASK: f32 = 21.0;
const BAD_POSITION: f32 = 22.0;
const BAD_LOG: f32 = 23.0;

fn declaration(id: ComponentId, name: &str, callback: u32, offset: f32) -> String {
    format!(
        r#"{{"id":{},"name":"{name}","summary":"",
          "fields":[{{"name":"offset","default":{offset},"range":[-32,32],"doc":""}}],
          "methods":[{{"name":"scaled","callback_id":{callback}0,"parameters":["factor"]}}],
          "behavior":{{"callback_id":{callback},"state_len":1,"hooks":{{
            "start":{{"reads":[],"writes":[]}},
            "update":{{"reads":["world_position"],"writes":["world_position"]}},
            "destroy":{{"reads":["world_position"],"writes":[]}}
          }}}}}}"#,
        id.0
    )
}

fn plugins() -> NativePlugins {
    let metadata = format!(
        r#"{{"format_version":1,"plugin_id":"fixture.native","components":[{},{}]}}"#,
        declaration(B, B_NAME, 2, 1.0),
        declaration(A, A_NAME, 1, -3.0),
    );
    let metadata = parse_plugin_metadata(metadata.as_bytes()).unwrap();
    let components = ProjectComponents::from_plugin_metadata([&metadata]).unwrap();
    let specs = metadata.components;
    let programs = specs
        .into_iter()
        .map(|component| {
            (
                ComponentId(component.id),
                Program {
                    component,
                    call: trusted_test_ffi,
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    NativePlugins {
        components,
        programs: Rc::new(programs),
    }
}

#[allow(unsafe_code)]
unsafe extern "C" fn trusted_test_ffi(
    input: *const BehaviorInputV1,
    out: *mut BehaviorOutputV1,
    capacity: u32,
    written: *mut u32,
) -> u32 {
    let size = size_of::<BehaviorOutputV1>() as u32;
    if capacity < size || input.is_null() || out.is_null() || written.is_null() {
        return 1;
    }
    // SAFETY: 原生宿主在整个调用内拥有三个独立的有效、对齐缓冲；不保留指针。
    let input = unsafe { &*input };
    if input.hook == xgc_base::plugin_abi::HOOK_METHOD
        && input.callback_id == 10
        && input.field_count == 2
    {
        let mut output = BehaviorOutputV1 {
            struct_size: size,
            state_len: 4,
            ..Default::default()
        };
        output.state[..4].copy_from_slice(&(input.fields[0] * input.fields[1]).to_le_bytes());
        // SAFETY: 入口已检查缓冲容量，两个独立输出由本次测试调用独占。
        unsafe {
            out.write(output);
            written.write(size);
        }
        return OK;
    }
    let permissions = match input.hook {
        HOOK_START => (0, false),
        HOOK_UPDATE => (WORLD_POSITION, true),
        HOOK_DESTROY => (WORLD_POSITION, false),
        _ => return 1,
    };
    if input.read_mask != permissions.0
        || input.state_len != 1
        || input.field_count != 1
        || (permissions.1 && !(input.dt.is_finite() && input.dt > 0.0))
        || (!permissions.1 && input.dt != 0.0)
    {
        return 1;
    }

    let offset = input.fields[0];
    let mut output = BehaviorOutputV1 {
        struct_size: size,
        state_len: 1,
        ..BehaviorOutputV1::default()
    };
    output.state[0] = input.state[0].wrapping_add(1);
    // 用宿主日志观察 ABI 输入；被拒绝的回调即使写了日志也不能泄出这里的内容。
    let message = format!("{} {offset} {}", input.state[0], input.world_position[0]);
    let Some(log) = output.log.get_mut(..message.len()) else {
        return 1;
    };
    log.copy_from_slice(message.as_bytes());
    output.log_len = message.len() as u32;
    if permissions.1 {
        output.write_mask = WORLD_POSITION;
        output.world_position = input.world_position;
        output.world_position[0] += offset;
        if offset == BAD_MASK {
            output.write_mask |= LOCAL_YXZ_DEGREES;
        } else if offset == BAD_POSITION {
            output.world_position[1] = f32::NAN;
        } else if offset == BAD_LOG {
            output.log_len = MAX_LOG_BYTES as u32 + 1;
        }
    }
    // SAFETY: 容量大小已检查。异常样例只破坏返回值的语义，不破坏缓冲边界。
    unsafe {
        out.write(output);
        written.write(size);
    }
    OK
}

struct ScriptFile(PathBuf);

impl ScriptFile {
    fn new(source: &str) -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "xgc_native_{}_{nonce}_{serial}",
            std::process::id()
        ));
        std::fs::create_dir(&root).unwrap();
        let file = Self(root);
        std::fs::write(file.0.join("driver.lua"), source).unwrap();
        file
    }

    fn component() -> ComponentData {
        ComponentData::from_component(&Script {
            paths: vec!["driver.lua".into()],
        })
    }
}

impl Drop for ScriptFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug)]
struct Event {
    entity: EntityId,
    component: String,
    hook: Hook,
    // 输入状态字节、组件字段值、调用前世界 X。
    input: [f32; 3],
}

type Events = Rc<RefCell<Vec<Event>>>;

fn runner(
    plugins: &NativePlugins,
    world: World,
    script: Option<&ScriptFile>,
) -> (ScriptedRunner, Events) {
    let assets = asset_paths(script.map(|script| script.0.as_path()), &[]);
    let (mut runner, _) = ScriptedRunner::with_assets(world, assets);
    let events = Events::default();
    let sink = events.clone();
    runner
        .set_native_plugins(
            plugins,
            move |NativeLog {
                      entity,
                      component,
                      hook,
                      message,
                  }| {
                let mut input = message
                    .split_ascii_whitespace()
                    .map(|value| value.parse::<f32>().unwrap());
                sink.borrow_mut().push(Event {
                    entity,
                    component: component.into(),
                    hook,
                    input: std::array::from_fn(|_| input.next().unwrap()),
                });
            },
        )
        .unwrap();
    (runner, events)
}

fn take(events: &Events) -> Vec<Event> {
    std::mem::take(&mut *events.borrow_mut())
}

fn order(events: &[Event]) -> Vec<(EntityId, &str, Hook)> {
    events
        .iter()
        .map(|event| (event.entity, event.component.as_str(), event.hook))
        .collect()
}

fn at(x: f32) -> Transform {
    Transform {
        position: [x, 0.0, 0.0],
        ..Transform::default()
    }
}

fn native_data(component: ComponentId) -> ComponentData {
    ComponentData {
        component,
        fields: Vec::new(),
    }
}

fn actor(id: EntityId, pose: Transform, mounts: &[ComponentId]) -> EntityData {
    let mut data = EntityData::new(id);
    data.components = vec![
        ComponentData::from_component(&pose),
        ComponentData::from_component(&GlobalTransform::default()),
    ];
    data.components
        .extend(mounts.iter().copied().map(native_data));
    data
}

fn scene(entities: Vec<EntityData>) -> WorldData {
    WorldData {
        next_id: 4,
        entities,
        ..WorldData::default()
    }
}

fn loaded(plugins: &NativePlugins, data: &WorldData) -> World {
    let mut world = plugins.components().create_world();
    world.restore_world_data(data).unwrap();
    world
}

fn set_offset(entity: EntityId, component: ComponentId, offset: f32) -> Command {
    Command::SetField {
        entity,
        component,
        field: "offset".into(),
        value: Value::F64(f64::from(offset)),
    }
}

fn pose(world: &World, id: EntityId) -> Transform {
    *world.get::<Transform>(world.key(id).unwrap()).unwrap()
}

#[test]
fn trusted_native_method_reads_fields_and_checks_abi_result() {
    let plugins = plugins();
    let world = loaded(&plugins, &scene(vec![actor(FIRST, at(0.), &[A])]));
    let before = world.state_hash();
    assert_eq!(
        plugins
            .invoke(&world, FIRST, A_NAME, "scaled", &[Value::F64(2.)])
            .unwrap(),
        Value::F64(-6.)
    );
    for invalid in [
        vec![],
        vec![Value::Bool(true)],
        vec![Value::F64(f32::MAX as f64)],
    ] {
        assert!(plugins
            .invoke(&world, FIRST, A_NAME, "scaled", &invalid)
            .is_err());
    }
    assert!(plugins
        .invoke(&world, FIRST, A_NAME, "unknown", &[])
        .is_err());
    assert_eq!(before, world.state_hash());
}

#[test]
fn native_runs_after_lua_before_hierarchy_and_reattaches_in_order() {
    use Hook::{Destroy, Start, Update};

    let plugins = plugins();
    let script = ScriptFile::new("function start(ctx) set_pos(ctx, -8, 0, 0) end");
    let mut root = actor(
        ROOT,
        Transform {
            scale: [2.0, 1.0, 1.0],
            ..at(10.0)
        },
        &[],
    );
    root.components.push(ScriptFile::component());
    let mut child = actor(FIRST, at(1.0), &[B, A]);
    child
        .components
        .push(ComponentData::from_component(&Parent { entity: ROOT }));
    let data = scene(vec![actor(SECOND, at(0.0), &[B]), child, root]);
    let (mut runner, events) = runner(&plugins, loaded(&plugins, &data), Some(&script));

    assert_eq!(runner.step().unwrap(), 0);
    let first = take(&events);
    assert_eq!(
        order(&first),
        [
            (FIRST, A_NAME, Start),
            (FIRST, A_NAME, Update),
            (FIRST, B_NAME, Start),
            (FIRST, B_NAME, Update),
            (SECOND, B_NAME, Start),
            (SECOND, B_NAME, Update),
        ]
    );
    assert_eq!(first[0].input, [0.0, -3.0, 0.0]);
    assert_eq!(
        first[1].input,
        [1.0, -3.0, -6.0],
        "必须先看到 Lua 对父节点的提交"
    );
    assert_eq!(
        first[3].input,
        [1.0, 1.0, -9.0],
        "后一个挂载读到前者刚写的世界点"
    );
    let world = runner.world();
    let key = world.key(FIRST).unwrap();
    assert_eq!(pose(world, FIRST).position, [0.0; 3]);
    assert_eq!(
        world.get::<GlobalTransform>(key).unwrap().position,
        [-8.0, 0.0, 0.0]
    );

    runner
        .apply_commands(vec![
            set_offset(FIRST, A, -4.0),
            Command::AddComponent {
                entity: FIRST,
                component: ComponentData::from_component(&Name::default()),
            },
        ])
        .unwrap();
    assert_ne!(runner.world().key(FIRST), Some(key));
    runner.step().unwrap();
    let moved = take(&events);
    assert_eq!(
        order(&moved),
        [
            (FIRST, A_NAME, Update),
            (FIRST, B_NAME, Update),
            (SECOND, B_NAME, Update)
        ]
    );
    assert_eq!(moved[0].input, [2.0, -4.0, -8.0], "换行不重启状态");

    runner
        .apply_commands(vec![
            Command::RemoveComponent {
                entity: FIRST,
                component: A,
            },
            Command::AddComponent {
                entity: FIRST,
                component: native_data(A),
            },
        ])
        .unwrap();
    runner.step().unwrap();
    let remounted = take(&events);
    assert_eq!(
        order(&remounted),
        [
            (FIRST, A_NAME, Destroy),
            (FIRST, A_NAME, Start),
            (FIRST, A_NAME, Update),
            (FIRST, B_NAME, Update),
            (SECOND, B_NAME, Update),
        ]
    );
    assert_eq!(
        remounted[0].input[..2],
        [3.0, -4.0],
        "卸载读取旧挂载值，不读取已重加的列"
    );
    assert_eq!(remounted[1].input, [0.0, -3.0, 0.0]);
    assert_eq!(remounted[2].input, [1.0, -3.0, -11.0]);
    assert_eq!(remounted[3].input[0], 3.0, "同一实体上没卸下的行为仍在继续");
}

#[test]
fn rejected_native_output_leaks_no_callback_state_pose_or_log() {
    use Hook::Update;

    let plugins = plugins();
    let data = scene(vec![
        actor(SECOND, at(-10.0), &[B]),
        actor(FIRST, at(0.0), &[B]),
    ]);
    let (mut runner, events) = runner(&plugins, loaded(&plugins, &data), None);
    runner.step().unwrap();
    take(&events);
    let before = pose(runner.world(), SECOND);
    assert_eq!(before.position, [-9.0, 0.0, 0.0]);
    let mut first_x = 1.0;
    for (offset, reason) in [
        (BAD_MASK, "WriteMask"),
        (BAD_POSITION, "NonfiniteTransform"),
        (BAD_LOG, "LogLength"),
    ] {
        runner
            .apply_commands(vec![set_offset(SECOND, B, offset)])
            .unwrap();
        let error = runner.step().unwrap_err();
        assert!(
            error.contains(&format!("原生行为 {B_NAME} 实体 {SECOND} Update")),
            "{error}"
        );
        assert!(error.contains(reason), "{error}");
        let logged = take(&events);
        assert_eq!(order(&logged), [(FIRST, B_NAME, Update)]);
        assert_eq!(logged[0].input[2], first_x);
        first_x += 1.0;
        assert_eq!(pose(runner.world(), FIRST).position, [first_x, 0.0, 0.0]);
        assert_eq!(pose(runner.world(), SECOND), before);
    }

    runner
        .apply_commands(vec![set_offset(SECOND, B, 1.0)])
        .unwrap();
    runner.step().unwrap();
    let recovered = take(&events);
    assert_eq!(
        order(&recovered),
        [(FIRST, B_NAME, Update), (SECOND, B_NAME, Update)]
    );
    assert_eq!(
        recovered[0].input,
        [5.0, 1.0, 4.0],
        "此前完成的回调不应被回滚"
    );
    assert_eq!(
        recovered[1].input,
        [2.0, 1.0, -9.0],
        "三个被拒绝的输出都不能写入实例状态"
    );
    assert_eq!(pose(runner.world(), SECOND).position, [-8.0, 0.0, 0.0]);
}

#[test]
fn native_scene_restore_rejects_before_teardown_and_restarts_same_id_after_commit() {
    use Hook::{Destroy, Start, Update};

    const ROOM: &str = "Scenes/room.json";
    const BAD: &str = "Scenes/bad.json";
    let plugins = plugins();
    let script = ScriptFile::new(
        r#"
local frame = 0
function update(ctx)
    frame = frame + 1
    if frame == 1 then
        load_scene(ctx, 'Scenes/bad.json')
    elseif frame == 2 then
        load_scene(ctx, 'Scenes/room.json')
    end
end
"#,
    );
    let reenter = scene(vec![actor(FIRST, at(4.0), &[A])]);
    let mut initial = reenter.clone();
    initial.entities[0].components.push(ScriptFile::component());
    let mut invalid = reenter.clone();
    let field = invalid.entities[0]
        .components
        .iter_mut()
        .find(|component| component.component == A)
        .unwrap();
    field.fields.push(("offset".into(), Value::F64(64.0)));
    let (mut runner, events) = runner(&plugins, loaded(&plugins, &initial), Some(&script));
    let catalog = SceneCatalog::from_world_paths(ROOM, [ROOM, BAD]);
    catalog.validate().unwrap();
    let requests = Rc::new(RefCell::new(Vec::new()));
    let observed = requests.clone();
    runner.set_scene_source(catalog, ROOM.into(), 4, move |file| {
        observed.borrow_mut().push(file.scene.clone());
        match file.scene.as_str() {
            ROOM => Ok(reenter.clone()),
            BAD => Ok(invalid.clone()),
            other => panic!("意外的关卡请求：{other}"),
        }
    });
    let key = runner.world().key(FIRST).unwrap();

    runner.step().unwrap();
    assert_eq!(&*requests.borrow(), &[BAD]);
    assert_eq!(runner.scene_generation(), 0);
    assert_eq!(&*runner.current_scene().unwrap(), ROOM);
    assert_eq!(runner.world().key(FIRST), Some(key));
    assert_eq!(pose(runner.world(), FIRST).position, [1.0, 0.0, 0.0]);
    assert_eq!(
        order(&take(&events)),
        [(FIRST, A_NAME, Start), (FIRST, A_NAME, Update)]
    );

    runner.step().unwrap();
    assert_eq!(&*requests.borrow(), &[BAD, ROOM]);
    let switched = take(&events);
    assert_eq!(
        order(&switched),
        [(FIRST, A_NAME, Update), (FIRST, A_NAME, Destroy)]
    );
    assert_eq!(
        switched[0].input,
        [2.0, -3.0, 1.0],
        "失败切关没有清除前一实例"
    );
    assert_eq!(
        switched[1].input,
        [3.0, -3.0, -2.0],
        "旧关卡卸载在新数据覆盖之前"
    );
    assert_eq!(runner.scene_generation(), 1);
    assert_ne!(runner.world().key(FIRST), Some(key));
    assert_eq!(pose(runner.world(), FIRST).position, [4.0, 0.0, 0.0]);

    runner.step().unwrap();
    let new = take(&events);
    assert_eq!(
        order(&new),
        [(FIRST, A_NAME, Start), (FIRST, A_NAME, Update)]
    );
    assert_eq!(new[0].input[0], 0.0);
    assert_eq!(new[1].input, [1.0, -3.0, 4.0]);

    runner
        .apply_commands(vec![set_offset(FIRST, A, 8.0)])
        .unwrap();
    let (world, _) = runner.into_parts();
    let stopped = take(&events);
    assert_eq!(
        order(&stopped),
        [(FIRST, A_NAME, Destroy)],
        "停止只卸载一次"
    );
    assert_eq!(stopped[0].input, [2.0, 8.0, 1.0], "停止读取最近提交的值");
    assert_eq!(pose(&world, FIRST).position, [1.0, 0.0, 0.0]);
}
