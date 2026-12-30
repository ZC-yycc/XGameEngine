//! 事件按持久实体编号和作者连线顺序执行。参数与命令协议使用相同的带类型 Value。
use crate::{Component, ComponentId, MethodAccess, UiInteraction, Value, World};
use xgc_base::EntityId;
use xgc_reflect::ReflectValue;

#[derive(Clone, Debug, PartialEq, ReflectValue)]
pub struct MethodAction {
    /// 空字符串表示按钮点击，其余是动画事件原名。
    pub animation: String,
    pub target: EntityId,
    pub component: String,
    pub method: String,
    pub arguments: String,
}

impl Default for MethodAction {
    fn default() -> Self {
        Self {
            animation: String::new(),
            target: EntityId::from_raw(0),
            component: String::new(),
            method: String::new(),
            arguments: "[]".into(),
        }
    }
}

impl MethodAction {
    pub fn args(&self) -> Result<Vec<Value>, String> {
        serde_json::from_str(&self.arguments).map_err(|e| {
            format!(
                "Invalid arguments for {}.{}: {e}",
                self.component, self.method
            )
        })
    }
}

#[derive(Clone, Debug, Default, Component)]
#[component(
    id = 0x0901,
    name = "logic.actions",
    doc = "按顺序调用按钮或动画事件绑定的组件方法"
)]
pub struct Actions {
    #[field(skip_hash)]
    pub bindings: Vec<MethodAction>,
}

impl World {
    /// 在脚本阶段开始前响应已产生的边沿，事件不消费 Lua 钩子的输入。
    pub fn dispatch_actions(&mut self) -> Result<(), String> {
        if self.count::<Actions>() == 0 {
            return Ok(());
        }
        let mut pending = Vec::new();
        self.for_each::<Actions>(|key, actions| {
            let Some(source) = self.entity(key) else {
                return;
            };
            let clicked = self.get::<UiInteraction>(key).is_some_and(|ui| ui.clicked);
            let mut collect = |animation: &str| {
                for action in actions.bindings.iter().filter(|a| a.animation == animation) {
                    pending.push((source, action.clone()));
                }
            };
            if clicked {
                collect("");
            }
            for event in self
                .animation_events()
                .iter()
                .filter(|event| event.entity == source && !event.name.is_empty())
            {
                collect(&event.name);
            }
        });
        if pending.is_empty() {
            return Ok(());
        }
        pending.sort_by_key(|(id, _)| *id);
        let registry = self.registry();
        for (source, action) in pending {
            let run = |world: &mut World| -> Result<(), String> {
                let schema = registry
                    .by_name(&action.component)
                    .ok_or("Missing target component")?;
                let call = world.plan_method(
                    action.target,
                    ComponentId(schema.id),
                    &action.method,
                    &action.args()?,
                    MethodAccess::Event,
                )?;
                if !call.commands.is_empty() {
                    world
                        .apply(&world.plan(call.commands))
                        .map_err(|e| format!("{e:?}"))?;
                }
                Ok(())
            };
            run(self).map_err(|reason| {
                format!(
                    "Action on #{source} to #{} {}.{} failed: {reason}",
                    action.target, action.component, action.method
                )
            })?;
        }
        Ok(())
    }
}
