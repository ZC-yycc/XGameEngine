//! 组件声明、只读检查与实例定位的界面。
use super::{egui, EditorApp};
use crate::{
    app::theme::*,
    properties::plugins::{PluginDetails, Source},
    EditorState,
};
use egui::{vec2, RichText, Ui};
use xgc_base::EntityId;
use xgc_reflect::{ComponentId, ComponentSchema};

impl Source<'_> {
    pub(super) fn link(&self, ui: &mut Ui) -> bool {
        let (rect, row) =
            ui.allocate_exact_size(vec2(ui.available_width(), 25.), egui::Sense::click());
        let p = ui.painter();
        if row.hovered() || row.has_focus() {
            p.rect_filled(rect, 2., BORDER);
        }
        glyph(
            p,
            egui::Rect::from_center_size(rect.left_center() + vec2(11., 0.), vec2(16., 16.)),
            Icon::Code,
            BLUE,
        );
        let font = egui::TextStyle::Body.resolve(ui.style());
        let action = p.text(
            rect.right_center() - vec2(6., 0.),
            egui::Align2::RIGHT_CENTER,
            "Plugin Details",
            font.clone(),
            BLUE,
        );
        let mut job = egui::text::LayoutJob::simple_singleline(self.name.to_owned(), font, INK);
        job.wrap = egui::text::TextWrapping::truncate_at_width(
            (rect.width() - action.width() - 42.).max(10.),
        );
        let label = p.layout_job(job);
        p.galley(
            rect.left_center() + vec2(26., -label.size().y * 0.5),
            label,
            INK,
        );
        row.on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!(
                "{}\n{}\n{}",
                self.name, self.schema.summary, self.declaration.metadata
            ))
            .clicked()
    }

    fn files(&self, ui: &mut Ui, details: &mut PluginDetails, state: &EditorState) {
        ui.add(egui::Label::new(RichText::new(self.name).strong()).wrap());
        for (title, path) in [
            ("Descriptor", &self.declaration.metadata),
            ("Library", &self.declaration.library),
        ] {
            ui.horizontal(|ui| {
                ui.allocate_ui(vec2(44., 22.), |ui| {
                    ui.set_width(44.);
                    ui.colored_label(MUTED, title);
                });
                let width = (ui.available_width() - 56.).max(40.);
                ui.allocate_ui(vec2(width, 22.), |ui| {
                    ui.set_width(width);
                    ui.add(egui::Label::new(path).truncate())
                        .on_hover_text(path);
                });
                if ui
                    .small_button("Copy")
                    .on_hover_text(format!("Copy {title} path"))
                    .clicked()
                {
                    ui.ctx().copy_text(path.clone());
                }
            });
        }
        ui.separator();
        ui.strong("Project verification");
        // 校验和执行都按完整声明集判断。其他插件缺少许可时，不能宣称本项可以运行。
        ui.horizontal(|ui| {
            let (color, status) = if details.files.is_ok() {
                (INK, "Plugin files match")
            } else {
                (GOLD, "Plugin verification failed")
            };
            ui.colored_label(color, status);
            if tool(ui, Icon::Refresh, "Verify Again", MUTED, false)
                .on_hover_text("Verify the manifest and file digests without loading libraries")
                .clicked()
            {
                details.verify(state);
                ui.ctx().request_repaint();
            }
        });
        if let Err(error) = &details.files {
            ui.add(egui::Label::new(RichText::new(error).color(GOLD)).wrap());
        }
        let grant = &details.grant;
        let (color, status) = if grant.is_ok() {
            (INK, "Startup trust matched")
        } else {
            (GOLD, "Startup trust missing")
        };
        ui.horizontal(|ui| {
            ui.colored_label(color, status)
                .on_hover_text("Checks launch permissions against the manifest from open time. Files are verified again before execution.");
            if grant.is_err() {
                let toggle = if details.show_reason {
                    "Hide Details"
                } else {
                    "Show Details"
                };
                if ui.small_button(toggle).clicked() {
                    details.show_reason = !details.show_reason;
                }
            }
        });
        if let Err(reason) = grant {
            ui.colored_label(
                MUTED,
                "Verify the source and restart with trust values from a trusted build.",
            );
            if details.show_reason {
                ui.add(egui::Label::new(&reason.reason).wrap());
                if ui.small_button("Copy Reason").clicked() {
                    ui.ctx().copy_text(reason.raw.clone());
                }
            }
        }
    }

    fn components(&self, ui: &mut Ui, details: &mut PluginDetails, state: &EditorState) {
        ui.separator();
        ui.strong("Declared components");
        for schema in self.schemas() {
            let id = ComponentId(schema.id);
            let button = egui::Button::new(&schema.name)
                .selected(id == details.viewing())
                .truncate();
            if ui
                .add_sized(vec2(ui.available_width(), 24.), button)
                .on_hover_text(format!(
                    "{}  #{}\n{}",
                    schema.name, schema.id, schema.summary
                ))
                .clicked()
            {
                details.select(state, id);
            }
        }
    }
}

fn fields(ui: &mut Ui, component: &ComponentSchema) {
    if !component.summary.is_empty() {
        ui.add(egui::Label::new(&component.summary).wrap());
    }
    for field in &component.fields {
        ui.add_space(3.);
        ui.horizontal_wrapped(|ui| {
            ui.strong(&field.name);
            if let Some(default) = field.default.as_f32() {
                let mut text = format!("Default {default}");
                if let Some(unit) = &field.unit {
                    text.push(' ');
                    text.push_str(unit);
                }
                ui.colored_label(MUTED, text);
            }
            for line in super::limits(field) {
                ui.colored_label(MUTED, line);
            }
        });
        if !field.doc.is_empty() {
            ui.add(egui::Label::new(&field.doc).wrap());
        }
    }
}

fn instances(ui: &mut Ui, rows: Vec<(EntityId, String)>) -> Option<EntityId> {
    ui.separator();
    if rows.is_empty() {
        ui.colored_label(MUTED, "Unused in this scene");
        return None;
    }
    ui.strong("Current scene");
    for (entity, name) in rows {
        let number = format!("#{entity}");
        let label = if name == number || name.trim().is_empty() {
            number
        } else {
            format!("{name} {number}")
        };
        let button = egui::Button::new(&label).truncate();
        if ui
            .push_id(entity, |ui| {
                ui.add_sized(vec2(ui.available_width(), 24.), button)
            })
            .inner
            .on_hover_text(format!("Locate {label}"))
            .clicked()
        {
            return Some(entity);
        }
    }
    None
}

impl EditorApp<'_> {
    pub(super) fn plugin_panel(&mut self, ui: &mut Ui) -> bool {
        let Some(mut details) = self.plugin_details.take() else {
            return false;
        };
        let Some(source) = details.source(&self.state) else {
            return false;
        };
        let mut back = false;
        heading(ui, Icon::Code, "Plugin Details", |ui| {
            back = ui
                .button("Back to Inspector")
                .on_hover_text("Esc")
                .clicked();
        });
        let mut locate = None;
        egui::ScrollArea::vertical()
            .id_salt(("plugin", self.state.inspected(), details.origin))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                source.files(ui, &mut details, &self.state);
                source.components(ui, &mut details, &self.state);
                if let Some(schema) = self.state.component_registry().get(details.viewing()) {
                    fields(ui, schema);
                    if let Some(entity) = instances(ui, details.instances(&self.state)) {
                        locate = Some((entity, schema.name.clone()));
                    }
                }
            });
        if let Some((id, name)) = locate {
            if self.reveal_inspected_object(id) {
                self.field_query.clone_from(&name);
                self.field_details = None;
                self.reveal_component = Some((id, name));
            }
        } else if !back {
            self.plugin_details = Some(details);
            return true;
        }
        ui.ctx().request_repaint();
        true
    }
}
