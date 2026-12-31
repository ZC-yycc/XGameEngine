//! 参数草稿只保留在面板中。点击执行后才用当前实体和最新组件值规划命令。
use super::{egui, field_rows, FieldControls, InspectorAction, Value};
use crate::{
    app::theme::{GOLD, MUTED},
    properties::{
        methods::{defaults, edit_argument, title},
        Draft,
    },
    EditorState,
};
use xgc_base::EntityId;
use xgc_world::MethodSchema;

pub(super) fn arguments(
    ui: &mut egui::Ui,
    state: &EditorState,
    method: &MethodSchema,
    args: &mut [Value],
    editable: bool,
) -> bool {
    let controls = FieldControls {
        resource: None,
        state,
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
                changed |= edit_argument(schema, arg, &edit.path, edit.value);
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
                        .data(|d| d.get_temp::<Draft<Vec<Value>>>(key))
                        .and_then(|draft| draft.take(state))
                        .unwrap_or_else(|| defaults(method));
                    let editable = !state.is_playing();
                    if arguments(ui, state, method, &mut args, editable) {
                        ui.data_mut(|d| d.insert_temp(key, Draft::new(state, args.clone())));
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
