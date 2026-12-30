//! 每个工具区只占一行页签。隐藏的是标题，内容和草稿仍归同一个工具实例。
use super::{Change, Tab, Windows, Zone};
use crate::app::theme::{BLUE, GOLD, MUTED};
use eframe::egui::{self, vec2, Align, Key, Layout, Ui};

#[derive(Default, Clone)]
struct Strip {
    first: usize,
    hover: Option<(bool, f64)>,
}

fn span(widths: &[f32], first: usize, budget: f32) -> std::ops::Range<usize> {
    let mut end = first;
    let mut used = 0.;
    while end < widths.len() && (end == first || used + widths[end] <= budget) {
        used += widths[end];
        end += 1;
    }
    first..end
}

impl Strip {
    fn visible(
        &mut self,
        widths: &[f32],
        budget: f32,
        current: usize,
        dragging: bool,
    ) -> std::ops::Range<usize> {
        self.first = self.first.min(widths.len() - 1);
        if !dragging {
            self.hover = None;
            self.first = self.first.min(current);
            while span(widths, self.first, budget).end <= current {
                self.first += 1;
            }
        }
        // 到达末端或增宽窗口时，用左边完整的页签补齐剩余空间。
        while self.first > 0 && span(widths, self.first - 1, budget).end == widths.len() {
            self.first -= 1;
        }
        span(widths, self.first, budget)
    }

    fn arrows(&mut self, ui: &mut Ui, range: std::ops::Range<usize>, count: usize) -> Option<bool> {
        let mut clicked = None;
        let mut hover = None;
        for next in [false, true] {
            let button = ui.add_sized([24., 22.], egui::Button::new(""));
            let center = button.rect.center();
            let x = if next { 2. } else { -2. };
            let over = button.dnd_hover_payload::<Tab>().is_some()
                && if next {
                    range.end < count
                } else {
                    range.start > 0
                };
            let stroke = if over {
                egui::Stroke::new(2., BLUE)
            } else {
                ui.style().interact(&button).fg_stroke
            };
            ui.painter().add(egui::Shape::line(
                vec![
                    center + vec2(-x, -4.),
                    center + vec2(x, 0.),
                    center + vec2(-x, 4.),
                ],
                stroke,
            ));
            if button.clicked() {
                clicked = Some(next);
            }
            if over {
                hover = Some(next);
            }
            button.on_hover_text(if next {
                "Next tab   Ctrl+Page Down"
            } else {
                "Previous tab   Ctrl+Page Up"
            });
        }
        // 拖动中停在箭头上翻页，只挪动可见范围。松手前不切换编辑对象。
        self.hover = hover.map(|next| {
            let now = ui.input(|i| i.time);
            let start = self.hover.filter(|h| h.0 == next).map_or(now, |h| h.1);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
            if now - start < 0.4 {
                return (next, start);
            }
            self.first = if next { self.first + 1 } else { self.first - 1 };
            (next, now)
        });
        clicked
    }
}

impl Windows {
    fn tool_tab(&mut self, ui: &mut Ui, tab: Tab, selected: Tab) {
        let response = ui
            .add(
                egui::Button::new(tab.title())
                    .selected(selected == tab)
                    .sense(egui::Sense::click_and_drag()),
            )
            .on_hover_text("Drag onto another tab to move. Double-click to maximize or restore.");
        crate::app::clicks::title_drag(&response, tab);
        if response.clicked() {
            self.groups.select(tab);
        }
        if crate::app::clicks::twice(&response, tab) {
            self.change = Some(Change::Zoom(Some(tab)));
        }
        if response
            .dnd_hover_payload::<Tab>()
            .is_some_and(|other| *other != tab)
        {
            let rect = response.rect;
            let after = ui.input(|i| {
                i.pointer
                    .hover_pos()
                    .is_some_and(|p| p.x >= rect.center().x)
            });
            let x = if after {
                rect.right() + 1.
            } else {
                rect.left() - 1.
            };
            ui.painter()
                .vline(x, rect.y_range(), egui::Stroke::new(2., BLUE));
            if let Some(source) = response.dnd_release_payload::<Tab>() {
                let target = self.groups.owner(tab).unwrap();
                self.change = Some(Change::Place(*source, target, Some((tab, after))));
                ui.ctx().request_repaint();
            }
        }
    }

    pub(super) fn has_draft(&self, tab: Tab) -> bool {
        match tab {
            Tab::Resources => self.pending_resource().is_some(),
            Tab::Animation => self.animation_draft().is_some(),
            Tab::Animator => self.graph_draft(),
            Tab::Lighting => self.light_draft(),
            Tab::Project => self.pending_settings(),
            Tab::Scenes => self.pending_order(),
            Tab::Curves => self.particle_draft.is_some(),
            Tab::MaterialPlan => self.materials.pending(),
            #[cfg(windows)]
            Tab::Build => self.pending_build(),
            _ => false,
        }
    }

    fn tab_list(&self, ui: &mut Ui, tabs: &[Tab], current: Tab) -> Option<Tab> {
        let key = ui.make_persistent_id("tab-search");
        let mut query = ui.data(|d| d.get_temp::<String>(key));
        let mut chosen = None;
        let mut open = false;
        ui.menu_button("All Tabs", |ui| {
            open = true;
            ui.set_width(218.);
            let opened = query.is_none();
            let search = query.get_or_insert_with(String::new);
            let input = ui.add(
                egui::TextEdit::singleline(search)
                    .hint_text("Search tabs")
                    .desired_width(f32::INFINITY),
            );
            if opened {
                input.request_focus();
            }
            let needle = search.trim().to_ascii_lowercase();
            let matches: Vec<_> = tabs
                .iter()
                .copied()
                .filter(|tab| tab.title().to_ascii_lowercase().contains(&needle))
                .collect();
            if matches.is_empty() {
                ui.colored_label(MUTED, "No matching tabs");
            }
            // 单行输入的默认回车会释放焦点。没有唯一目标时，让后续按键继续编辑查询。
            let enter = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let submit = enter && matches.len() == 1;
            if enter && !submit {
                input.request_focus();
            }
            // 无匹配时菜单很短。重开后不能沿用旧高度，否则第三行只剩半个点击区。
            let row = 23.;
            let gap = ui.spacing().item_spacing.y;
            let height = 8. * (row + gap) - gap;
            let mut list = egui::ScrollArea::vertical()
                .id_salt("open-tools")
                .min_scrolled_height(height)
                .max_height(height);
            if input.changed() {
                list = list.vertical_scroll_offset(0.);
            }
            list.show(ui, |ui| {
                ui.set_width(208.);
                for tab in matches {
                    let mut item = egui::Button::new(tab.title())
                        .selected(tab == current)
                        .frame(false)
                        .min_size(vec2(206., row));
                    if self.has_draft(tab) {
                        item = item.shortcut_text(egui::RichText::new("Draft").color(GOLD));
                    }
                    let response = ui.add(item);
                    if opened && current == tab {
                        response.scroll_to_me(Some(Align::Center));
                    }
                    if response.clicked() || submit {
                        chosen = Some(tab);
                        ui.close_menu();
                    }
                }
            });
        });
        if !open || chosen.is_some() {
            ui.data_mut(|d| d.remove::<String>(key));
        } else if let Some(query) = query {
            ui.data_mut(|d| d.insert_temp(key, query));
        }
        chosen
    }

    pub(super) fn tab_strip(
        &mut self,
        ui: &mut Ui,
        zone: Zone,
        selected: Tab,
        width: f32,
        step: Option<bool>,
    ) {
        let tabs: Vec<_> = if self.compact {
            self.groups.tabs().collect()
        } else {
            self.groups.zone(zone).tabs.clone()
        };
        // 同一帧前面的命令也可能关闭别组页签，不能沿用旧下标。
        let Some(current) = tabs.iter().position(|t| *t == selected) else {
            return;
        };
        let gap = ui.spacing().item_spacing.x;
        let font = egui::TextStyle::Button.resolve(ui.style());
        let widths: Vec<_> = tabs
            .iter()
            .map(|t| {
                let text = ui
                    .painter()
                    .layout_no_wrap(t.title().into(), font.clone(), MUTED);
                text.size().x.ceil() + 2. * ui.spacing().button_padding.x + gap
            })
            .collect();
        let overflow = widths.iter().sum::<f32>() > width + gap;
        let id = ui.make_persistent_id("tool-strip");
        let mut strip = ui.data(|d| d.get_temp::<Strip>(id)).unwrap_or_default();
        let dragging = egui::DragAndDrop::has_payload_of_type::<Tab>(ui.ctx());
        let range = if overflow {
            strip.visible(&widths, width - 134., current, dragging)
        } else {
            strip = Strip::default();
            0..tabs.len()
        };
        let mut navigate = step;
        let mut chosen = None;
        ui.allocate_ui_with_layout(
            vec2(width, 22.),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(width);
                for &tab in &tabs[range.clone()] {
                    self.tool_tab(ui, tab, selected);
                }
                if overflow {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        chosen = self.tab_list(ui, &tabs, selected);
                        ui.allocate_ui_with_layout(
                            vec2(53., 22.),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                navigate = strip.arrows(ui, range, tabs.len()).or(step);
                            },
                        );
                    });
                }
            },
        );
        if let Some(tab) = chosen {
            self.groups.select(tab);
        } else if let Some(next) = navigate {
            let offset = if next { 1 } else { tabs.len() - 1 };
            self.groups.select(tabs[(current + offset) % tabs.len()]);
        }
        ui.data_mut(|d| d.insert_temp(id, strip));
    }
}
