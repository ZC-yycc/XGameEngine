//! 字段详情只在作者展开时读取一次来源，确认时重新规划并核对，避免逐帧读盘和误还原。
use super::{egui, FieldControls, InspectorAction, BAR, BLUE, GOLD, INK, MUTED};
use crate::{app::theme::describe, EditorState};
use std::{cell::Cell, path::PathBuf};
use xgc_base::EntityId;
use xgc_reflect::{FieldSchema, Value};
use xgc_world::{Command, Plan};

pub(in crate::app) struct Details {
    pub entity: EntityId,
    pub component: u32,
    pub path: String,
    revision: u64,
    playing: bool,
    source: Option<Result<(PathBuf, Plan), String>>,
}

impl Details {
    pub(super) fn is_stale(&self, state: &EditorState) -> bool {
        self.playing != state.is_playing()
            || (!self.playing && self.revision != state.world().revision())
    }
    pub(super) fn open(
        state: &EditorState,
        entity: EntityId,
        component: u32,
        path: String,
        writable: bool,
    ) -> Self {
        let source = (writable && state.can_revert_prefab())
            .then(|| state.prefab_field_plan(entity, component, &path));
        Self {
            entity,
            component,
            path,
            revision: state.world().revision(),
            playing: state.is_playing(),
            source,
        }
    }

    pub(super) fn apply(self, state: &mut EditorState) -> Result<String, String> {
        let (old_path, old) = self.source.ok_or("请先查看预制体来源")??;
        if state.selected() != Some(self.entity) {
            return Err("选中对象已变化，请重新查看字段".into());
        }
        let (path, plan) = state.prefab_field_plan(self.entity, self.component, &self.path)?;
        if path != old_path
            || plan.base_revision != old.base_revision
            || plan.commands != old.commands
        {
            return Err("实例或预制体已变化，请重新查看字段".into());
        }
        if !plan.is_empty() {
            state.apply_edit_plan(&plan)?;
        }
        Ok(format!("已还原 {}", self.path))
    }
}

pub(super) struct Context<'a> {
    pub component: u32,
    pub name: &'a str,
    pub gain_status: Option<&'static str>,
    pub parent: Option<&'a str>,
    pub open: Option<&'a Details>,
    pub action: Cell<Option<InspectorAction>>,
}

impl Context<'_> {
    pub fn parent_link(&self, ui: &mut egui::Ui, leaf: &Value) {
        if let Some(label) = self.parent {
            if ui
                .add_sized(ui.available_size(), egui::Button::new(label).truncate())
                .on_hover_text(label)
                .clicked()
            {
                self.action.set(Some(InspectorAction::Parent));
            }
        } else {
            ui.colored_label(GOLD, format!("父级不可用  {}", describe(leaf)));
        }
    }

    pub fn showing(&self, path: &str) -> bool {
        self.open.is_some_and(|d| d.path == path)
    }

    pub fn toggle(&self, path: &str, writable: bool) {
        self.action.set(Some(if self.showing(path) {
            InspectorAction::CloseDetails
        } else {
            InspectorAction::Inspect {
                component: self.component,
                path: path.to_owned(),
                writable,
            }
        }));
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    controls: FieldControls<'_>,
    schema: &FieldSchema,
    path: &str,
    value: &Value,
    caption: Option<&str>,
) {
    let Some(ctx) = controls.context.filter(|c| c.showing(path)) else {
        return;
    };
    let full = format!("{}.{path}", ctx.name);
    let current = super::values::describe_field(schema, value);
    egui::Frame::none()
        .fill(BAR)
        .rounding(3.)
        .inner_margin(6.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(egui::RichText::new(&full).color(INK)).wrap());
            if !schema.doc.trim().is_empty() {
                ui.add(egui::Label::new(&schema.doc).wrap());
            }
            ui.horizontal(|ui| {
                ui.colored_label(MUTED, &schema.ty);
                if !controls.editable {
                    ui.colored_label(MUTED, "只读");
                }
                if ui.small_button("复制路径").clicked() {
                    ui.ctx().copy_text(full);
                }
                if ui.small_button("复制值").clicked() {
                    ui.ctx().copy_text(match value {
                        Value::String(raw) => raw.clone(),
                        _ => current.clone(),
                    });
                }
            });
            // 长值在面板内换行。复制仍取未经截断的原文。
            if let Some(status) = ctx.gain_status {
                ui.colored_label(MUTED, format!("{status}，下方为组件存值"));
            }
            if let Some(label) = caption {
                ui.colored_label(MUTED, label);
            }
            ui.add(egui::Label::new(&current).wrap());
            let Some(source) = ctx.open.and_then(|d| d.source.as_ref()) else {
                return;
            };
            ui.separator();
            match source {
                Err(message) => {
                    ui.add(egui::Label::new(egui::RichText::new(message).color(GOLD)).wrap());
                }
                Ok((file, plan)) => {
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    ui.horizontal(|ui| {
                        ui.colored_label(MUTED, "预制体");
                        ui.add(egui::Label::new(name.as_ref()).truncate())
                            .on_hover_text(file.display().to_string());
                    });
                    // 变换计划还包含子树的派生写入，只展示当前字段的目标值。
                    let target = plan.commands.iter().find_map(|cmd| match cmd {
                        Command::SetField {
                            entity,
                            component,
                            field,
                            value,
                        } if component.0 == ctx.component
                            && field == path
                            && ctx.open.is_some_and(|d| d.entity == *entity) =>
                        {
                            Some(value)
                        }
                        _ => None,
                    });
                    if let Some(target) = target {
                        ui.add(
                            egui::Label::new(super::values::describe_field(schema, target)).wrap(),
                        );
                        if ui
                            .add_enabled(controls.editable, egui::Button::new("还原此字段"))
                            .clicked()
                        {
                            ctx.action.set(Some(InspectorAction::Revert));
                        }
                    } else if plan.is_empty() {
                        ui.colored_label(MUTED, "与来源一致");
                    }
                }
            }
        });
}

pub(super) fn column_width(ui: &egui::Ui) -> f32 {
    let key = egui::Id::new("inspector-column-ratio");
    let ratio = ui.data(|data| data.get_temp::<f32>(key)).unwrap_or(0.43);
    let room = ui.available_width();
    (room * ratio).clamp(60., (room - 142.).max(60.))
}

pub(super) fn label(
    ui: &mut egui::Ui,
    label: &str,
    path: &str,
    schema: &FieldSchema,
    controls: FieldControls<'_>,
) {
    // 只在两列之间接收拖动，不与数值拖动、选择资源和展开详情争抢命中区。
    let key = egui::Id::new("inspector-column-ratio");
    let room = ui.available_width();
    let limit = (room - 142.).max(60.);
    let width = column_width(ui);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, ui.spacing().interact_size.y),
        egui::Sense::click(),
    );
    let gap = egui::Rect::from_min_max(
        rect.right_top(),
        egui::pos2(ui.next_widget_position().x, rect.bottom()),
    );
    let divider = ui
        .interact(
            gap,
            response.id.with("resize"),
            egui::Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        .on_hover_text("拖动调整列宽，双击复位");
    if divider.dragged() || divider.hovered() {
        ui.painter()
            .vline(gap.center().x, gap.y_range(), egui::Stroke::new(1., MUTED));
    }
    if divider.double_clicked() {
        ui.data_mut(|data| data.remove::<f32>(key));
    } else if divider.dragged() && room > 142. {
        let next = (width + divider.drag_delta().x).clamp(60., limit) / room;
        ui.data_mut(|data| data.insert_temp(key, next));
    }
    let active = controls.context.is_some_and(|ctx| ctx.showing(path));
    let color = if active {
        BLUE
    } else if response.hovered() || response.has_focus() {
        INK
    } else {
        MUTED
    };
    let mut job = egui::text::LayoutJob::simple_singleline(
        label.into(),
        egui::TextStyle::Body.resolve(ui.style()),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let text = ui.painter().layout_job(job);
    ui.painter().galley(
        rect.left_center() - egui::vec2(0., text.size().y / 2.),
        text,
        color,
    );
    if response.clicked() {
        if let Some(ctx) = controls.context {
            ctx.toggle(path, controls.editable);
        }
    }
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{label}  {}\n点击查看字段详情", schema.ty));
    super::field_menu(response, schema, path, controls);
}
