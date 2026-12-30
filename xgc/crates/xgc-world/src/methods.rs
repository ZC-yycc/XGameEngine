//! 函数只能操作组件副本。将差异还原为字段命令，历史、回放和脚本不重新执行函数。
use crate::{
    Command, Component, ComponentId, MethodAccess, Transform, TransformIntent, Value, Velocity,
    World,
};
use xgc_base::EntityId;
use xgc_reflect::reflect_methods;

#[derive(Debug)]
pub struct MethodCall {
    pub result: Option<Value>,
    pub commands: Vec<Command>,
}

pub fn evaluate_method<T: Component>(
    component: &T,
    entity: EntityId,
    name: &str,
    args: &[Value],
    access: MethodAccess,
) -> Result<MethodCall, String> {
    let method = T::methods()
        .iter()
        .find(|m| m.schema.name == name)
        .ok_or_else(|| format!("Unknown method {}.{name}", T::NAME))?;
    let mut copy = component.clone();
    let result = method.evaluate(&mut copy, access, args)?;
    let mut commands = Vec::new();
    if method.schema.mutable {
        for field in T::fields() {
            let value = copy
                .get_field(field.name)
                .ok_or_else(|| format!("Missing field {}", field.name))?;
            if component.get_field(field.name).as_ref() == Some(&value) {
                continue;
            }
            if field.read_only || !value.is_finite() || !value.fits(&field.ty) {
                return Err(format!("Invalid write to {}.{}", T::NAME, field.name));
            }
            component.validate_field(field.name, &value)?;
            commands.push(Command::SetField {
                entity,
                component: T::ID,
                field: field.name.to_owned(),
                value,
            });
        }
    }
    Ok(MethodCall { result, commands })
}

impl World {
    /// 以持久 ID 解析当前行。规划与应用分开，便于编辑器撤销及远程确认。
    pub fn plan_method(
        &self,
        entity: EntityId,
        component: ComponentId,
        name: &str,
        args: &[Value],
        access: MethodAccess,
    ) -> Result<MethodCall, String> {
        let (_, meta) = self
            .meta_by_id(entity)
            .ok_or_else(|| format!("Missing entity #{entity}"))?;
        let column = self.archetypes[meta.archetype as usize]
            .columns
            .get(&component)
            .ok_or_else(|| format!("Missing component {component} on #{entity}"))?;
        let mut call = column.call_method(meta.row as usize, entity, name, args, access)?;
        if component == Transform::ID && !call.commands.is_empty() {
            let mut intent = TransformIntent::new(entity);
            for cmd in &call.commands {
                let Command::SetField { field, value, .. } = cmd else {
                    unreachable!()
                };
                let change = TransformIntent::from_local_field(entity, field, value)
                    .ok_or("Invalid transform")?;
                intent.local_position = change.local_position.or(intent.local_position);
                intent.rotation = change.rotation.or(intent.rotation);
                intent.scale = change.scale.or(intent.scale);
            }
            call.commands = crate::plan_transform(self, &intent)?;
        }
        Ok(call)
    }

    pub fn invoke(
        &mut self,
        entity: EntityId,
        component: &str,
        method: &str,
        args: &[Value],
    ) -> Result<Option<Value>, String> {
        let id = self
            .factories
            .iter()
            .find_map(|(id, factory)| match factory {
                crate::ComponentFactory::Typed(f) if f.name == component => Some(*id),
                _ => None,
            })
            .ok_or_else(|| format!("Unknown typed component {component}"))?;
        let call = self.plan_method(entity, id, method, args, MethodAccess::Rust)?;
        if !call.commands.is_empty() {
            self.apply(&self.plan(call.commands))
                .map_err(|errors| format!("{errors:?}"))?;
        }
        Ok(call.result)
    }
}

#[reflect_methods]
impl Transform {
    /// 按父空间偏移局部位置。
    #[xgc_function(script, editor, agent, event)]
    pub fn translate(&mut self, delta: [f32; 3]) {
        for (axis, offset) in self.position.iter_mut().zip(delta) {
            *axis += offset;
        }
    }

    /// 读取局部位置。
    #[xgc_function(script, editor, agent)]
    pub fn local_position(&self) -> [f32; 3] {
        self.position
    }

    /// 将局部位置、旋转和缩放恢复为单位变换。
    #[xgc_function(script, editor, event)]
    pub fn reset_local(&mut self) {
        *self = Self::default();
    }
}

#[reflect_methods]
impl Velocity {
    /// 读取线速度大小。
    #[xgc_function(script, editor, agent)]
    pub fn speed(&self) -> f32 {
        let [x, y, z] = self.linear;
        x.hypot(y).hypot(z)
    }

    /// 按倍率调整线速度。
    #[xgc_function(script, editor, agent, event)]
    pub fn scale_speed(&mut self, factor: f32) {
        self.linear = self.linear.map(|v| v * factor);
    }

    /// 将线速度归零。
    #[xgc_function(script, editor, event)]
    pub fn stop(&mut self) {
        self.linear = [0.; 3];
    }
}
