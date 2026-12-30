//! 每一行是一条有序事件绑定。方法从目标实体的实际组件和事件权限过滤。
use super::{egui, methods, FieldEdit, GOLD, MUTED};
use crate::EditorState;
use xgc_base::EntityId;
use xgc_reflect::{Component, ReflectValue};
use xgc_world::{
    Actions, Animator, ComponentId, MethodAccess, MethodAction, MethodSchema, UiInteraction,
};

fn available(state: &EditorState, target: EntityId) -> Vec<(String, MethodSchema)> {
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

fn assign(action: &mut MethodAction, component: &str, method: &MethodSchema) {
    action.component = component.to_owned();
    action.method = method.name.clone();
    action.arguments =
        serde_json::to_string(&methods::defaults(method)).expect("已注册的缺省值可序列化");
}

fn node(ui: &mut egui::Ui, state: &EditorState, action: &mut MethodAction, events: &[String]) {
    let event_label = |event: &str| {
        if event.is_empty() {
            "On click".to_string()
        } else {
            format!("On animation  {event}")
        }
    };
    egui::ComboBox::from_id_salt("trigger")
        .width(ui.available_width())
        .selected_text(event_label(&action.animation))
        .show_ui(ui, |ui| {
            for event in events {
                ui.selectable_value(&mut action.animation, event.clone(), event_label(event));
            }
        });
    if !events.contains(&action.animation) {
        ui.colored_label(GOLD, "Choose an event on this object");
    }
    ui.label("Target");
    let changed = methods::choose_target(ui, state, &mut action.target, true);
    let choices = available(state, action.target);
    if changed {
        if let Some((component, method)) = choices.first() {
            assign(action, component, method);
        } else {
            action.component.clear();
            action.method.clear();
            action.arguments = "[]".into();
        }
    }
    if choices.is_empty() {
        ui.colored_label(GOLD, "Choose an object with an event method");
        return;
    }
    let label = if action.method.is_empty() {
        "Choose method".into()
    } else {
        format!("{}  {}", action.component, methods::title(&action.method))
    };
    egui::ComboBox::from_id_salt("method")
        .width(ui.available_width())
        .selected_text(&label)
        .show_ui(ui, |ui| {
            for (component, method) in &choices {
                if ui
                    .selectable_label(
                        *component == action.component && method.name == action.method,
                        format!("{}  {}", component, methods::title(&method.name)),
                    )
                    .clicked()
                {
                    assign(action, component, method);
                }
            }
        })
        .response
        .on_hover_text(label);
    let Some((component, method)) = choices
        .iter()
        .find(|(component, m)| *component == action.component && m.name == action.method)
    else {
        ui.colored_label(GOLD, "Method unavailable. Choose another.");
        return;
    };
    match action.args() {
        Ok(mut args) if method.check(MethodAccess::Event, &args).is_ok() => {
            if methods::arguments(ui, state, method, &mut args, true) {
                if let Ok(json) = serde_json::to_string(&args) {
                    action.arguments = json;
                }
            }
        }
        _ => {
            ui.colored_label(GOLD, "Arguments no longer match");
            if ui.button("Reset arguments").clicked() {
                assign(action, component, method);
            }
        }
    }
}

pub(super) fn draw(ui: &mut egui::Ui, state: &EditorState, entity: EntityId) -> Option<FieldEdit> {
    let world = state.world();
    let key = world.key(entity)?;
    let before = &world.get::<Actions>(key)?.bindings;
    let mut bindings = before.clone();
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
    ui.add_enabled_ui(!state.is_playing(), |ui| {
        let mut remove = None;
        let mut swap = None;
        let count = bindings.len();
        for (i, action) in bindings.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("Action {}", i + 1));
                    if ui.add_enabled(i > 0, egui::Button::new("Up")).clicked() {
                        swap = Some((i, i - 1));
                    }
                    if ui
                        .add_enabled(i + 1 < count, egui::Button::new("Down"))
                        .clicked()
                    {
                        swap = Some((i, i + 1));
                    }
                    if ui.button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
                node(ui, state, action, &events);
            });
        }
        if let Some(i) = remove {
            bindings.remove(i);
        }
        if let Some((i, j)) = swap {
            bindings.swap(i, j);
        }
        if let Some(event) = events.first() {
            if ui.button("Add action").clicked() {
                let mut action = MethodAction {
                    animation: event.clone(),
                    target: entity,
                    ..Default::default()
                };
                if let Some((component, method)) = available(state, entity).first() {
                    assign(&mut action, component, method);
                }
                bindings.push(action);
            }
        } else {
            ui.colored_label(MUTED, "Add UI interaction or an animation event first");
        }
    });
    (&bindings != before).then(|| FieldEdit {
        path: "bindings".into(),
        value: bindings.to_value(),
    })
}
