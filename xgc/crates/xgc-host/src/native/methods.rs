//! 只有已完成显式授信与库装载的宿主可执行原生方法，普通反射读取不触发 DLL。
use super::NativePlugins;
use xgc_base::{
    plugin_abi::{
        validate_behavior_output, BehaviorInputV1, BehaviorOutputV1, HOOK_METHOD, MAX_FIELDS,
        MAX_STATE_BYTES,
    },
    EntityId,
};
use xgc_world::{ComponentId, MethodAccess, Value, World};

impl NativePlugins {
    #[allow(unsafe_code)]
    pub fn invoke(
        &self,
        world: &World,
        entity: EntityId,
        component: &str,
        name: &str,
        args: &[Value],
    ) -> Result<Value, String> {
        if !self.components.matches_world(world) {
            return Err("世界与受信插件目录不匹配".into());
        }
        let schema = self
            .components
            .registry()
            .by_name(component)
            .ok_or("未登记组件")?;
        let id = ComponentId(schema.id);
        let program = self.programs.get(&id).ok_or("未授权的插件组件")?;
        let spec = program
            .component
            .methods
            .iter()
            .find(|m| m.name == name)
            .ok_or("未声明原生方法")?;
        let method = schema
            .methods
            .iter()
            .find(|m| m.name == name)
            .ok_or("缺少方法签名")?;
        method.check(MethodAccess::Rust, args)?;
        let key = world.key(entity).ok_or("原生方法目标不存在")?;
        if !world.has_component(key, id) {
            return Err("目标未挂载原生组件".into());
        }
        let mut fields = [0.; MAX_FIELDS];
        let count = schema.fields.len() + args.len();
        if count > MAX_FIELDS {
            return Err("原生方法参数超出缓冲区".into());
        }
        for (slot, field) in fields.iter_mut().zip(&schema.fields) {
            *slot = world
                .get_field(entity, id, &field.name)
                .and_then(|v| v.as_f32())
                .ok_or("缺少输入字段")?;
        }
        for (slot, value) in fields[schema.fields.len()..].iter_mut().zip(args) {
            *slot = value
                .as_f32()
                .filter(|n| n.is_finite())
                .ok_or("参数超出 f32 范围")?;
        }
        let input = BehaviorInputV1 {
            struct_size: size_of::<BehaviorInputV1>() as u32,
            callback_id: spec.callback_id,
            hook: HOOK_METHOD,
            field_count: count as u32,
            fields,
            entity_id: entity.raw(),
            read_mask: 0,
            dt: 0.,
            state_len: 0,
            reserved: 0,
            state: [0; MAX_STATE_BYTES],
            local_yxz_degrees: [0.; 3],
            world_position: [0.; 3],
        };
        let mut output = BehaviorOutputV1::default();
        let mut written = 0;
        // SAFETY: 仅调用宿主已授权的入口，缓冲区由本次调用独占，返回后先验证长度和写权限。
        let status = unsafe {
            (program.call)(
                &input,
                &mut output,
                size_of::<BehaviorOutputV1>() as u32,
                &mut written,
            )
        };
        let log = validate_behavior_output(&output, status, written, 0, 4)
            .map_err(|e| format!("拒绝方法输出 {e:?}"))?;
        let result = f32::from_le_bytes(output.state[..4].try_into().expect("固定四字节"));
        if !result.is_finite() || !log.is_empty() {
            return Err("无效的原生标量方法输出".into());
        }
        Ok(Value::F64(f64::from(result)))
    }
}
