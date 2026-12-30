//! 多选只开放已登记的引用。所有入口都先预览，确认后才修改整个选区。
use super::{egui, EditorApp, FieldSchema, BAR, BLUE, GOLD, INK, MUTED};
use crate::{
    app::resource_picker::{dropped_asset, filename},
    resource_ops::{Binding, Library},
};
use xgc_world::Script;

pub(super) type Request = (Binding, Option<String>);

pub(super) fn binding(component: u32, schema: &FieldSchema) -> Option<Binding> {
    let slot = Binding::from_component(component)?;
    if schema.read_only || slot.field() != schema.name {
        return None;
    }
    let field = if slot == Binding::Script(None) {
        schema.element.as_deref()?
    } else {
        schema
    };
    (!field.read_only && field.asset == Some(slot.schema())).then_some(slot)
}

pub(super) fn label(component: u32, schema: &FieldSchema) -> Option<&'static str> {
    binding(component, schema).map(|b| {
        if b == Binding::Script(None) {
            "Scripts"
        } else {
            b.label()
        }
    })
}

fn display(library: &Library, slot: Binding, reference: &str) -> (String, egui::Color32) {
    if reference.is_empty() {
        ("None".into(), MUTED)
    } else if let Some(path) = library.resolve(slot, reference) {
        (filename(path), INK)
    } else {
        (format!("Missing  {}", filename(reference)), GOLD)
    }
}

pub(super) fn summary(app: &EditorApp<'_>, slot: Binding) -> Option<String> {
    let id = *app.state.group().first()?;
    if slot == Binding::Script(None) {
        let world = app.state.world();
        let n = world.get::<Script>(world.key(id)?)?.paths.len();
        return Some(format!("{n} mounted"));
    }
    Some(display(app.resources.as_ref()?, slot, slot.current(&app.state, id)?).0)
}

pub(super) fn draw(
    ui: &mut egui::Ui,
    app: &EditorApp<'_>,
    library: &Library,
    slot: Binding,
) -> Option<Request> {
    let state = &app.state;
    let ids = state.group();
    let world = state.world();
    let scripts = |id| {
        world
            .key(id)
            .and_then(|k| world.get::<Script>(k))
            .map(|s| s.paths.as_slice())
            .unwrap_or_default()
    };
    let mut request = None;
    egui::Frame::none()
        .fill(BAR)
        .inner_margin(6.)
        .rounding(3.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut pick = |ui: &mut egui::Ui, slot: Binding, label: String| {
                let r = ui
                    .button(egui::RichText::new(label).color(BLUE))
                    .on_hover_text(format!(
                        "Choose or drop a file for {} on {} objects, then review and apply.",
                        slot.label(),
                        ids.len()
                    ));
                if let Some(path) = dropped_asset(ui, &r, slot) {
                    request = Some((slot, Some(path)));
                } else if r.clicked() {
                    let first = slot.current(state, ids[0]);
                    let common = first
                        .filter(|_| ids[1..].iter().all(|&id| slot.current(state, id) == first));
                    request = Some((
                        slot,
                        common
                            .and_then(|s| library.resolve(slot, s))
                            .map(str::to_owned),
                    ));
                }
            };
            let script = slot == Binding::Script(None);
            if script {
                let n = ids
                    .iter()
                    .map(|&id| scripts(id).len())
                    .min()
                    .unwrap_or_default();
                ui.horizontal_wrapped(|ui| {
                    pick(ui, slot, "Add Script".into());
                    for i in 0..n {
                        pick(ui, Binding::Script(Some(i)), format!("Script {}", i + 1));
                    }
                });
            } else {
                pick(ui, slot, format!("Select {}", slot.label()));
            }
            egui::ScrollArea::vertical()
                .id_salt("current-references")
                .max_height(110.)
                .auto_shrink([false, true])
                .show_rows(ui, ui.spacing().interact_size.y, ids.len(), |ui, rows| {
                    for &id in &ids[rows] {
                        ui.horizontal(|ui| {
                            if script {
                                ui.colored_label(MUTED, format!("#{id}"));
                                let paths = scripts(id);
                                let list = paths
                                    .iter()
                                    .enumerate()
                                    .map(|(i, s)| {
                                        format!("{}. {}", i + 1, display(library, slot, s).0)
                                    })
                                    .collect::<Vec<_>>()
                                    .join("    ");
                                if paths.is_empty() {
                                    ui.colored_label(MUTED, "None");
                                } else {
                                    ui.add(egui::Label::new(&list).truncate())
                                        .on_hover_text(format!("{}\n{}", list, paths.join("\n")));
                                }
                            } else {
                                let raw = slot.current(state, id).unwrap_or_default();
                                let (name, color) = display(library, slot, raw);
                                ui.colored_label(MUTED, format!("#{id}"));
                                if let Some(path) = library.resolve(slot, raw) {
                                    if ui
                                        .add(egui::Button::new(name).truncate())
                                        .on_hover_text(format!(
                                            "Preview for all selected objects\n{path}\n{raw}"
                                        ))
                                        .clicked()
                                    {
                                        request = Some((slot, Some(path.to_owned())));
                                    }
                                } else {
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(name).color(color))
                                            .truncate(),
                                    )
                                    .on_hover_text(raw);
                                }
                            }
                        });
                    }
                });
        });
    request
}
