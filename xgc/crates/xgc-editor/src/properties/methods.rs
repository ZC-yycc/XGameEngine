//! 方法和事件共用注册表描述，调用时交给世界按 Editor 权限重新规划。
use super::{components::Target, EditorState, EntityId};
use xgc_reflect::Component;
use xgc_reflect::{FieldPath, FieldSchema, Value};
use xgc_world::{Animator, ComponentId, MethodAccess, MethodAction, MethodSchema, UiInteraction};

impl Target {
    pub(crate) fn invoke(
        &self,
        state: &mut EditorState,
        component: u32,
        method: &str,
        args: &[Value],
    ) -> Result<Option<Value>, String> {
        self.check(state)?;
        let world = state.world();
        let call = world
            .plan_method(
                self.entity,
                ComponentId(component),
                method,
                args,
                MethodAccess::Editor,
            )
            .map_err(|_| format!("Cannot run {method}. Check the arguments and target."))?;
        if !call.commands.is_empty() {
            let plan = world.plan(call.commands);
            state
                .apply_edit_plan(&plan)
                .map_err(|_| format!("Could not apply {method} to #{}", self.entity))?;
        }
        Ok(call.result)
    }
}

/// 参数编辑只改局部值，嵌套路径同样受字段的只读和类型约束。
pub(crate) fn edit_argument(
    schema: &FieldSchema,
    arg: &mut Value,
    path: &str,
    value: Value,
) -> bool {
    let Ok(path) = FieldPath::parse(path) else {
        return false;
    };
    if path.root() != schema.name {
        return false;
    }
    let Ok(field) = path.writable_schema(schema) else {
        return false;
    };
    if !value.is_finite() || !field.fits(&value) || path.read(arg).ok() == Some(&value) {
        return false;
    }
    path.replace(arg, value).is_ok()
}

pub(crate) fn title(name: &str) -> String {
    let mut label = name.replace('_', " ");
    if let Some(first) = label.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    label
}

pub(crate) fn matches(method: &MethodSchema, query: &str, all: bool) -> bool {
    method.allows(MethodAccess::Editor)
        && (all
            || "methods".contains(query)
            || title(&method.name).to_lowercase().contains(query)
            || method.name.to_lowercase().contains(query))
}

pub(crate) fn defaults(method: &MethodSchema) -> Vec<Value> {
    method
        .parameters
        .iter()
        .map(|p| p.default.clone())
        .collect()
}

pub(crate) fn available(state: &EditorState, target: EntityId) -> Vec<(String, MethodSchema)> {
    let Some(key) = state.world().key(target) else {
        return vec![];
    };
    let mut out = vec![];
    for schema in state.component_registry().schema().types {
        if !schema.methods.is_empty() && state.world().has_component(key, ComponentId(schema.id)) {
            for method in schema
                .methods
                .into_iter()
                .filter(|m| m.allows(MethodAccess::Event))
            {
                out.push((schema.name.clone(), method));
            }
        }
    }
    out
}

pub(crate) fn assign(action: &mut MethodAction, component: &str, method: &MethodSchema) {
    action.component = component.to_owned();
    action.method = method.name.clone();
    action.arguments = serde_json::to_string(&defaults(method)).expect("已注册的缺省值可序列化");
}

/// 点击触发器使用空名，同名动画事件只呈现一次，保留首次出现的次序。
pub(crate) fn events(state: &EditorState, entity: EntityId) -> Vec<String> {
    let world = state.world();
    let Some(key) = world.key(entity) else {
        return vec![];
    };
    let mut events = Vec::new();
    if world.has_component(key, UiInteraction::ID) {
        events.push(String::new());
    }
    if let Some(animator) = world.get::<Animator>(key) {
        for event in &animator.events {
            if !event.name.is_empty() && !events.contains(&event.name) {
                events.push(event.name.clone());
            }
        }
    }

    events
}

pub(crate) fn new_action(state: &EditorState, entity: EntityId, event: &str) -> MethodAction {
    let mut action = MethodAction {
        animation: event.into(),
        target: entity,
        ..Default::default()
    };
    if let Some((component, method)) = available(state, entity).first() {
        assign(&mut action, component, method);
    }
    action
}
