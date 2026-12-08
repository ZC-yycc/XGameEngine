//! 原生钩子在 Lua 提交之后执行；每次回调先验证完整结果，再提交运行值。

use std::{collections::BTreeMap, mem::size_of, rc::Rc};

use xgc_base::plugin_abi::{
    validate_behavior_output, BehaviorInputV1, BehaviorOutputV1, LOCAL_YXZ_DEGREES, MAX_FIELDS,
    MAX_STATE_BYTES, WORLD_POSITION,
};
use xgc_base::plugin_metadata::{Access, Hook};
use xgc_base::EntityId;
use xgc_script::{euler_to_quat, local_position, quat_to_euler, world_position};
use xgc_world::{AttachmentStamp, ComponentId, GlobalTransform, Transform, Value, World};

use super::{LogSink, NativeLog, Program};

type Mount = (EntityId, ComponentId);
type State = [u8; MAX_STATE_BYTES];

#[derive(Default)]
struct Readback {
    fields: [f32; MAX_FIELDS],
    angles: [f32; 3],
    position: [f32; 3],
}

struct Mounted {
    stamp: AttachmentStamp,
    state: State,
    // Remove/Add 能在同一事务内提交。卸载只能读旧实例的值，不能误读新挂载。
    for_destroy: Readback,
}

pub(crate) struct NativeStage {
    programs: Rc<BTreeMap<ComponentId, Program>>,
    mounted: BTreeMap<Mount, Mounted>,
    step_mounts: Vec<(EntityId, ComponentId, AttachmentStamp)>,
    parents: Vec<GlobalTransform>,
    log: Box<LogSink>,
}

impl NativeStage {
    pub(super) fn new(programs: Rc<BTreeMap<ComponentId, Program>>, log: Box<LogSink>) -> Self {
        Self {
            programs,
            mounted: BTreeMap::new(),
            step_mounts: Vec::new(),
            parents: Vec::new(),
            log,
        }
    }

    pub(crate) fn run(&mut self, world: &mut World, dt: f32) -> Result<(), String> {
        self.retire(Some(world), false)?;
        // 变换的写回不改结构，但不能在借用 World 的挂载迭代器期间写它。
        self.step_mounts.clear();
        self.step_mounts.extend(world.f32_attachments());
        for &(entity, component, stamp) in &self.step_mounts {
            let Some(program) = self.programs.get(&component) else {
                continue;
            };
            let mount = (entity, component);
            let log = self.log.as_mut();
            let parents = &mut self.parents;
            let mounted = match self.mounted.entry(mount) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let mut instance = Mounted {
                        stamp,
                        state: [0; MAX_STATE_BYTES],
                        for_destroy: Readback::default(),
                    };
                    if let Some(start) = Invocation::new(program, mount, Hook::Start) {
                        start.live(world, &mut instance.state, 0.0, parents, log)?;
                    }
                    entry.insert(instance)
                }
            };
            let result = Invocation::new(program, mount, Hook::Update).map_or(Ok(()), |update| {
                update.live(world, &mut mounted.state, dt, parents, log)
            });
            if let Some(destroy) = Invocation::new(program, mount, Hook::Destroy) {
                mounted.for_destroy = destroy.read(world, parents)?;
            }
            result?;
        }
        Ok(())
    }

    pub(crate) fn retire_world(&mut self, world: &World) {
        if let Err(error) = self.retire(Some(world), true) {
            eprintln!("{error}");
        }
    }

    fn retire(&mut self, world: Option<&World>, all: bool) -> Result<(), String> {
        let mut first_error = None;
        // BTreeMap 的 retain 按键的升序访问。卸载失败仍移除该实例并继续余下的卸载。
        self.mounted.retain(|&mount, mounted| {
            let present = world.filter(|world| {
                world.f32_attachment_stamp(mount.0, mount.1) == Some(mounted.stamp)
            });
            if !all && present.is_some() {
                return true;
            }
            if let Some(destroy) = Invocation::new(&self.programs[&mount.1], mount, Hook::Destroy) {
                let result = (|| {
                    if let Some(world) = present {
                        mounted.for_destroy = destroy.read(world, &mut self.parents)?;
                    }
                    destroy.call(
                        &mounted.for_destroy,
                        &mut mounted.state,
                        0.0,
                        self.log.as_mut(),
                        |_| Ok(()),
                    )
                })();
                if let Err(error) = result {
                    first_error.get_or_insert(error);
                }
            }
            false
        });
        first_error.map_or(Ok(()), Err)
    }
}

impl Drop for NativeStage {
    fn drop(&mut self) {
        if let Err(error) = self.retire(None, true) {
            eprintln!("{error}");
        }
    }
}

struct Invocation<'a> {
    program: &'a Program,
    mount: Mount,
    hook: Hook,
    access: Access,
}

impl<'a> Invocation<'a> {
    fn new(program: &'a Program, mount: Mount, hook: Hook) -> Option<Self> {
        Some(Self {
            program,
            mount,
            hook,
            access: program.component.behavior.hooks.get(hook)?,
        })
    }

    fn error(&self, detail: impl std::fmt::Display) -> String {
        format!(
            "原生行为 {} 实体 {} {:?}：{detail}",
            self.program.component.name, self.mount.0, self.hook,
        )
    }

    fn read(&self, world: &World, parents: &mut Vec<GlobalTransform>) -> Result<Readback, String> {
        let mut inputs = Readback::default();
        for (slot, field) in inputs.fields.iter_mut().zip(&self.program.component.fields) {
            let Some(Value::F64(value)) = world.get_field(self.mount.0, self.mount.1, &field.name)
            else {
                return Err(self.error(format_args!("无法读取字段 {}", field.name)));
            };
            *slot = value as f32;
        }
        if self.access.reads & LOCAL_YXZ_DEGREES != 0 {
            if let Some(pose) = world
                .key(self.mount.0)
                .and_then(|key| world.get::<Transform>(key))
            {
                inputs.angles = quat_to_euler(pose.rotation);
            }
        }
        if self.access.reads & WORLD_POSITION != 0 {
            inputs.position = world_position(world, self.mount.0, parents).unwrap_or_default();
        }
        Ok(inputs)
    }

    fn live(
        &self,
        world: &mut World,
        state: &mut State,
        dt: f32,
        parents: &mut Vec<GlobalTransform>,
        log: &mut LogSink,
    ) -> Result<(), String> {
        let readback = self.read(world, parents)?;
        self.call(&readback, state, dt, log, |output| {
            self.write_transform(world, parents, output)
        })
    }

    #[allow(unsafe_code)]
    fn call(
        &self,
        reads: &Readback,
        state: &mut State,
        dt: f32,
        log: &mut LogSink,
        write: impl FnOnce(&BehaviorOutputV1) -> Result<(), String>,
    ) -> Result<(), String> {
        let spec = &self.program.component;
        let input = BehaviorInputV1 {
            struct_size: size_of::<BehaviorInputV1>() as u32,
            callback_id: spec.behavior.callback_id,
            hook: self.hook.number(),
            read_mask: self.access.reads,
            entity_id: self.mount.0.raw(),
            dt,
            field_count: spec.fields.len() as u32,
            state_len: spec.behavior.state_len,
            reserved: 0,
            fields: reads.fields,
            state: *state,
            local_yxz_degrees: reads.angles,
            world_position: reads.position,
        };
        let mut output = BehaviorOutputV1::default();
        let mut written = 0;
        // SAFETY: 入口已通过可信路径和描述符校验；三个借用指针均由宿主持有，调用结束即失效。
        let status = unsafe {
            (self.program.call)(
                &input,
                &mut output,
                size_of::<BehaviorOutputV1>() as u32,
                &mut written,
            )
        };
        let message = validate_behavior_output(
            &output,
            status,
            written,
            self.access.writes,
            input.state_len,
        )
        .map_err(|error| self.error(format_args!("拒绝 ABI 输出：{error:?}")))?;
        write(&output)?;
        let length = input.state_len as usize;
        state[..length].copy_from_slice(&output.state[..length]);
        if !message.is_empty() {
            log(NativeLog {
                entity: self.mount.0,
                component: &spec.name,
                hook: self.hook,
                message,
            });
        }
        Ok(())
    }

    fn write_transform(
        &self,
        world: &mut World,
        parents: &mut Vec<GlobalTransform>,
        output: &BehaviorOutputV1,
    ) -> Result<(), String> {
        let entity = self.mount.0;
        if output.write_mask == 0 {
            return Ok(());
        }
        let position = (output.write_mask & WORLD_POSITION != 0)
            .then(|| local_position(world, entity, output.world_position, parents));
        let rotation = (output.write_mask & LOCAL_YXZ_DEGREES != 0)
            .then(|| euler_to_quat(output.local_yxz_degrees));
        if position
            .iter()
            .flatten()
            .chain(rotation.iter().flatten())
            .any(|value| !value.is_finite())
        {
            return Err(self.error("父链换算后的变换必须有限"));
        }
        let transform = world
            .key(entity)
            .and_then(|key| world.get_mut::<Transform>(key))
            .ok_or_else(|| self.error("实体没有可写的 Transform"))?;
        // 运行系统写回不触碰编辑事务 revision；两个变换字段一起提交。
        if let Some(position) = position {
            transform.position = position;
        }
        if let Some(rotation) = rotation {
            transform.rotation = rotation;
        }
        Ok(())
    }
}
