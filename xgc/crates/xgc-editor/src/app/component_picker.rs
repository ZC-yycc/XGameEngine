//! 添加组件只读取当前工程的注册表。搜索和浏览不创建组件，也不写入编辑历史。
use super::{scene_prompt::Prompt, theme::*, EditorApp, EntityId};
use crate::ComponentRow;
use eframe::egui::{self, RichText};

pub(super) struct ComponentPicker {
    entity: EntityId,
    entries: Vec<(String, bool)>,
    query: String,
    focus: bool,
}

impl EditorApp<'_> {
    pub(super) fn request_component_picker(&mut self, entity: EntityId, rows: &[ComponentRow]) {
        let mut names = self.state.component_names();
        names.sort();
        let entries = names
            .into_iter()
            .map(|name| {
                let present = rows.iter().any(|row| row.name == name);
                (name, present)
            })
            .collect();
        self.prompt = Some(Prompt::Component(ComponentPicker {
            entity,
            entries,
            query: String::new(),
            focus: true,
        }));
    }

    pub(super) fn attach_component(&mut self, entity: EntityId, name: String) -> String {
        if let Err(err) = self.state.add_component(entity, &name) {
            return err;
        }
        let message = format!("已添加 {name}");
        // 成功后再解除属性过滤，避免新组件被之前的搜索或折叠隐藏。
        self.field_query.clear();
        self.reveal_component = Some((entity, name));
        message
    }

    pub(super) fn show_component_picker(
        &mut self,
        ctx: &egui::Context,
        mut picker: ComponentPicker,
    ) {
        if self.state.is_playing() || self.state.selected() != Some(picker.entity) {
            return;
        }
        let dialog = egui::Modal::new(egui::Id::new("component-picker"))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(16.))
            .show(ctx, |ui| picker.draw(ui));
        if dialog.should_close() || dialog.inner.1 {
            return;
        }
        if let Some(name) = dialog.inner.0 {
            self.status = Some(self.attach_component(picker.entity, name));
            ctx.request_repaint();
        } else {
            self.prompt = Some(Prompt::Component(picker));
        }
    }
}

impl ComponentPicker {
    fn draw(&mut self, ui: &mut egui::Ui) -> (Option<String>, bool) {
        ui.set_width((ui.ctx().screen_rect().width() - 56.).clamp(240., 460.));
        ui.spacing_mut().item_spacing.y = 6.;
        ui.horizontal(|ui| {
            icon(ui, Icon::Layers, BLUE);
            ui.label(RichText::new("添加组件").strong().size(18.));
            ui.colored_label(MUTED, format!("实体 #{}", self.entity.raw()));
        });
        let filter = search(ui, &mut self.query, "搜索组件名称或分类");
        if self.focus {
            filter.request_focus();
            // 首遍测量窗口和滚动条，再按实际高度居中，避免首个可点击帧跳位。
            ui.ctx().request_discard("组件选择器初始布局");
        }
        let q = self.query.trim().to_lowercase();
        let rows: Vec<_> = self
            .entries
            .iter()
            .filter(|(name, _)| q.is_empty() || name.to_lowercase().contains(&q))
            .collect();
        // 只在搜索框按回车且只有一个明确匹配时提交，不能跳过已有项误加相邻组件。
        let enter = filter.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let unique = !q.is_empty() && rows.len() == 1 && !rows[0].1;
        let mut choice = None;
        if enter && unique {
            choice = Some(rows[0].0.clone());
        } else if enter {
            filter.request_focus();
        }
        let height = (ui.ctx().screen_rect().height() - 198.).clamp(120., 326.);
        let mut list = egui::ScrollArea::vertical()
            .min_scrolled_height(height)
            .max_height(height)
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.focus) || filter.changed() {
            list = list.vertical_scroll_offset(0.);
        }
        let count = rows.len();
        list.show(ui, |ui| {
            if rows.is_empty() {
                ui.add_space(24.);
                ui.vertical_centered(|ui| {
                    ui.label("没有匹配的组件");
                    ui.colored_label(MUTED, "试试名称的一部分，或清空搜索。");
                });
            }
            let mut group = None;
            for (name, present) in rows {
                let category = name.split_once('.').map_or("其他", |(prefix, _)| prefix);
                if group != Some(category) {
                    group = Some(category);
                    ui.colored_label(BLUE, category);
                }
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 68.).max(72.);
                    let button = egui::Button::new(name.as_str())
                        .min_size(egui::vec2(width, 26.))
                        .truncate();
                    if ui
                        .add_enabled(!*present, button)
                        .on_hover_text(name)
                        .clicked()
                    {
                        choice = Some(name.clone());
                    }
                    if *present {
                        ui.colored_label(MUTED, "已添加");
                    }
                });
            }
        });
        ui.separator();
        let cancel = ui
            .horizontal(|ui| {
                ui.colored_label(MUTED, format!("{count} 项"));
                if unique {
                    ui.colored_label(GREEN, "回车添加");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    tool(ui, Icon::Close, "取消", MUTED, false).clicked()
                })
                .inner
            })
            .inner;
        (choice, cancel)
    }
}
