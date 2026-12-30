//! 参数草稿只保留在面板中。点击执行后才用当前实体和最新组件值规划命令。
use super::{egui, field_rows, FieldControls, InspectorAction, Value};
use crate::{
    app::theme::{describe, GOLD, MUTED},
    EditorState,
};
use xgc_base::EntityId;
use xgc_world::{ComponentId, FieldPath, MethodAccess, MethodSchema};

pub(super) fn title(name: &str) -> String {
    let mut label = name.replace('_', " ");
    if let Some(first) = label.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    label
}

pub(super) fn matches(method: &MethodSchema, query: &str, all: bool) -> bool {
    method.allows(MethodAccess::Editor)
        && (all
            || "methods".contains(query)
            || title(&method.name).to_lowercase().contains(query)
            || method.name.to_lowercase().contains(query))
}

pub(super) fn defaults(method: &MethodSchema) -> Vec<Value> {
    method
        .parameters
        .iter()
        .map(|p| p.default.clone())
        .collect()
}

pub(super) fn arguments(
    ui: &mut egui::Ui,
    state: &EditorState,
    method: &MethodSchema,
    args: &mut [Value],
    editable: bool,
) -> bool {
    let controls = FieldControls {
        resource: None,
        editable,
        context: None,
    };
    let mut changed = false;
    for (schema, arg) in method.parameters.iter().zip(args) {
        ui.push_id(&schema.name, |ui| {
            if let Value::Entity(raw) = arg {
                ui.label(&schema.name);
                let mut id = EntityId::from_raw(*raw);
                if choose_target(ui, state, &mut id, editable) {
                    *raw = id.raw();
                    changed = true;
                }
            } else if let Some(edit) =
                field_rows(ui, std::iter::once((schema, &*arg)), "", controls)
            {
                if let Ok(path) = FieldPath::parse(&edit.path) {
                    changed |= path.replace(arg, edit.value).is_ok();
                }
            }
        });
    }
    changed
}

pub(super) fn choose_target(
    ui: &mut egui::Ui,
    state: &EditorState,
    id: &mut EntityId,
    editable: bool,
) -> bool {
    let before = *id;
    let selected = state
        .world()
        .key(*id)
        .map(|key| format!("#{}  {}", id, state.entity_row(*id, key).name))
        .unwrap_or_else(|| format!("Missing object #{id}"));
    ui.add_enabled_ui(editable, |ui| {
        egui::ComboBox::from_id_salt("target")
            .width(ui.available_width())
            .selected_text(&selected)
            .show_ui(ui, |ui| {
                for target in state.entities() {
                    let label = format!("#{}  {}", target.id, target.name);
                    ui.selectable_value(id, target.id, &label)
                        .on_hover_text(label);
                }
            })
            .response
            .on_hover_text(selected);
    });
    before != *id
}

pub(super) fn draw(
    ui: &mut egui::Ui,
    state: &EditorState,
    component: u32,
    methods: &[MethodSchema],
    search: bool,
) -> Option<InspectorAction> {
    if methods.is_empty() {
        return None;
    }
    let mut action = None;
    egui::CollapsingHeader::new("Methods")
        .id_salt(("methods", search))
        .default_open(search)
        .show(ui, |ui| {
            for method in methods {
                let id = ui.make_persistent_id((state.path(), &method.name));
                let mut active = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(search);
                let label = title(&method.name);
                let row = ui.add_sized(
                    [ui.available_width(), 22.],
                    egui::Button::new(label).selected(active).truncate(),
                );
                if row.on_hover_text(&method.name).clicked() {
                    active = !active;
                    ui.data_mut(|d| d.insert_temp(id, active));
                }
                if !active {
                    continue;
                }
                ui.push_id(id, |ui| {
                    let key = id.with("args");
                    let mut args = ui
                        .data(|d| d.get_temp::<Vec<Value>>(key))
                        .unwrap_or_else(|| defaults(method));
                    let editable = !state.is_playing();
                    if arguments(ui, state, method, &mut args, editable) {
                        ui.data_mut(|d| d.insert_temp(key, args.clone()));
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                editable,
                                egui::Button::new(if method.mutable { "Run" } else { "Read" }),
                            )
                            .clicked()
                        {
                            action = Some(InspectorAction::Invoke {
                                component,
                                method: method.name.clone(),
                                args,
                            });
                        }
                        if let Some(ret) = &method.returns {
                            ui.colored_label(MUTED, format!("Returns {}", ret.ty));
                        }
                        if !editable {
                            ui.colored_label(GOLD, "Stop Play to run");
                        }
                    });
                });
            }
        });
    action
}

pub(super) fn invoke(
    state: &mut EditorState,
    entity: EntityId,
    component: u32,
    method: &str,
    args: &[Value],
) -> String {
    if state.is_playing() || state.inspected() != Some(entity) {
        return "Select the object in Edit mode".into();
    }
    let world = state.world();
    let call = match world.plan_method(
        entity,
        ComponentId(component),
        method,
        args,
        MethodAccess::Editor,
    ) {
        Ok(call) => call,
        Err(_) => return format!("Cannot run {method}. Check the arguments and target."),
    };
    if !call.commands.is_empty() {
        let plan = world.plan(call.commands);
        if state.apply_edit_plan(&plan).is_err() {
            return format!("Could not apply {method} to #{entity}");
        }
    }
    match call.result {
        Some(value) => format!("{} = {}", title(method), describe(&value)),
        None => format!("Ran {method} on #{entity}"),
    }
}
