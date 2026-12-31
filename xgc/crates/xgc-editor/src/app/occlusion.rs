//! 在原视图绘制时截取一次实例索引，面板的搜索和重排只读这次快照。
use super::{theme::*, EditorApp};
use crate::EditorState;
use eframe::egui::{self, vec2, RichText, Ui};
use xgc_base::EntityId;
use xgc_render::{ViewVisibility, VisibilityCapture};
mod plot;

#[derive(Default)]
pub(super) struct Occlusion {
    pub request: bool,
    pub sample: Option<Sample>,
    pub sequence: u64,
    game: bool,
    query: String,
    only_culled: bool,
    error: bool,
}

pub(super) struct Sample {
    pub scene: Option<Report>,
    pub game: Option<Report>,
    source: crate::profiler::Source,
    revision: u64,
    epoch: u64,
    stale: bool,
}

pub(super) struct Report {
    pub view: ViewVisibility,
    names: Vec<String>,
    plot: plot::Map,
    filter: Option<(bool, String)>,
    rows: Vec<usize>,
}

impl Report {
    fn new(state: &EditorState, view: ViewVisibility) -> Self {
        let names = view
            .instances
            .iter()
            .map(|item| {
                let id = item.entity;
                let name = state
                    .world()
                    .key(id)
                    .and_then(|k| state.world().get::<xgc_world::Name>(k));
                match name {
                    Some(name) if !name.value.is_empty() => format!("#{id}  {}", name.value),
                    _ => format!("#{id}"),
                }
            })
            .collect();
        Self {
            names,
            plot: plot::Map::new(&view),
            view,
            filter: None,
            rows: Vec::new(),
        }
    }

    fn summary(&self, ui: &mut Ui) {
        let view = &self.view;
        let count = view.instances.len();
        let mode = if view.groups == 0 {
            "Direct submission"
        } else {
            "Grouped instances"
        };
        ui.strong(mode)
            .on_hover_text("Only eligible large static batches use frustum culling. Kept instances may still fail the depth test.");
        egui::Grid::new("visibility-counts")
            .num_columns(2)
            .spacing([12., 4.])
            .show(ui, |ui| {
                for (label, n, color) in [
                    ("Candidates", count, INK),
                    ("Kept", count - view.culled, GREEN),
                    ("Culled", view.culled, GOLD),
                    ("Groups", view.groups, INK),
                    ("Mesh calls", view.draw_calls, INK),
                ] {
                    ui.colored_label(MUTED, label);
                    ui.colored_label(color, n.to_string());
                    ui.end_row();
                }
                if view.shadow_passes > 0 {
                    ui.colored_label(MUTED, "Sun skips").on_hover_text(format!(
                        "Total instances skipped across {} directional shadow cascades",
                        view.shadow_passes
                    ));
                    ui.label(view.shadow_culled.to_string());
                    ui.end_row();
                }
            });
    }

    fn list(
        &mut self,
        ui: &mut Ui,
        selected: Option<EntityId>,
        query: &mut String,
        only: &mut bool,
        stale: bool,
    ) -> Option<EntityId> {
        let mut chosen = None;
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 116.).max(75.);
            ui.allocate_ui(vec2(width, 24.), |ui| search(ui, query, "Name or #ID"));
            ui.checkbox(only, "Culled only");
        });
        let key = (*only, query.trim().to_lowercase());
        let changed = self.filter.as_ref() != Some(&key);
        if changed {
            self.rows.clear();
            let number = key.1.strip_prefix('#').map(|s| s.parse::<u64>().ok());
            self.rows
                .extend(self.names.iter().enumerate().filter_map(|(i, name)| {
                    let item = &self.view.instances[i];
                    let matches = match number {
                        Some(expected) => Some(item.entity.raw()) == expected,
                        None => key.1.is_empty() || name.to_lowercase().contains(&key.1),
                    };
                    (matches && (!*only || item.culled)).then_some(i)
                }));
            self.filter = Some(key);
        }
        if self.rows.is_empty() {
            ui.colored_label(MUTED, "No matching instances");
            return None;
        }
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("visibility-list")
            .auto_shrink([false, false]);
        if changed {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll.show_rows(ui, 24., self.rows.len(), |ui, rows| {
            for &idx in &self.rows[rows] {
                let item = &self.view.instances[idx];
                let id = item.entity;
                let label = &self.names[idx];
                let group = item
                    .group
                    .map_or_else(|| "Direct".to_owned(), |i| format!("Group {}", i + 1));
                let [x, y, z] = item.position;
                ui.horizontal(|ui| {
                    let color = if item.culled { GOLD } else { GREEN };
                    let state = if item.culled { "Culled" } else { "Kept" };
                    ui.add_sized(
                        vec2(50., 24.),
                        egui::Label::new(RichText::new(state).color(color)),
                    );
                    let w = ui.available_width();
                    let button = egui::Button::new(label)
                        .selected(Some(id) == selected)
                        .truncate();
                    let response = ui.add_enabled(!stale, button.min_size(vec2(w, 24.)));
                    let tip = format!(
                        "{label}\n{group}    [{x:.2}, {y:.2}, {z:.2}]\nSkipped shadow passes    {}",
                        item.shadow_culled
                    );
                    if response
                        .on_hover_text(&tip)
                        .on_disabled_hover_text(tip)
                        .clicked()
                        && !stale
                    {
                        chosen = Some(id);
                    }
                });
            }
        });
        chosen
    }
}

impl Occlusion {
    pub fn finish(&mut self, state: &EditorState, capture: Option<VisibilityCapture>) {
        self.request = false;
        self.error = capture.is_none();
        self.sample = capture.map(|frame| {
            self.sequence += 1;
            if frame.scene.is_none() {
                self.game = true;
            }
            if frame.game.is_none() {
                self.game = false;
            }
            let report = |v| Report::new(state, v);
            Sample {
                scene: frame.scene.map(report),
                game: frame.game.map(report),
                source: crate::profiler::Source::capture(state),
                revision: state.world().revision(),
                epoch: state.world().hierarchy_epoch(),
                stale: false,
            }
        });
    }

    // 关闭窗口时也要作废旧快照。新一轮运行可能再次从相同的关卡代数与实体编号开始。
    pub(super) fn sync(&mut self, state: &EditorState) {
        if let Some(sample) = &mut self.sample {
            if !sample.source.current(state) {
                self.sample = None;
                return;
            }
            sample.stale |= sample.revision != state.world().revision()
                || sample.epoch != state.world().hierarchy_epoch();
        }
    }

    fn draw(&mut self, ui: &mut Ui, state: &EditorState, zoomed: bool) -> Option<EntityId> {
        self.sync(state);
        let narrow = ui.available_width() < 840.;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Frustum culling");
            if ui
                .add_enabled(!zoomed, egui::Button::new("Capture Frame"))
                .on_hover_text("Read the next rendered frame without advancing Play")
                .on_disabled_hover_text("Restore the window to render a frame")
                .clicked()
            {
                self.request = true;
                ui.ctx().request_repaint();
            }
            if ui
                .add_enabled(self.sample.is_some(), egui::Button::new("Clear"))
                .clicked()
            {
                self.sample = None;
                self.request = false;
            }
            if let Some(sample) = &self.sample {
                ui.separator();
                for (game, label, has) in [
                    (false, "Scene View", sample.scene.is_some()),
                    (true, "Game View", sample.game.is_some()),
                ] {
                    if ui
                        .add_enabled(has, egui::Button::new(label).selected(self.game == game))
                        .on_disabled_hover_text("Open this view and capture another frame")
                        .clicked()
                    {
                        self.game = game;
                    }
                }
                let mode = if state.is_playing() { "Play" } else { "Edit" };
                ui.colored_label(MUTED, format!("{mode} #{}", self.sequence));
            }
        });
        if self.error {
            ui.colored_label(GOLD, "Capture failed. Check the viewport and try again.");
        }
        let Some(sample) = &mut self.sample else {
            if !self.error {
                ui.label("Capture a rendered Scene or Game view to inspect its mesh instances.");
            }
            ui.colored_label(MUTED, "Depth occlusion data is unavailable.");
            return None;
        };
        let stale = sample.stale;
        if stale {
            ui.colored_label(GOLD, "World changed. Capture again to select objects.");
        }
        let report = if self.game {
            sample.game.as_mut()
        } else {
            sample.scene.as_mut()
        }?;
        let selected = state.selected();
        let mut chosen = None;
        ui.separator();
        let header = |ui: &mut Ui, report: &Report, h: f32| {
            ui.allocate_ui_with_layout(
                vec2(180., h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(180.);
                    report.summary(ui);
                },
            );
            ui.separator();
            let w = if narrow {
                ui.available_width()
            } else {
                (ui.available_width() * 0.48).min(520.)
            };
            report.plot.show(ui, vec2(w, h), &report.view, selected);
        };
        let h = ui.available_height().max(162.);
        let height = if narrow {
            (h * 0.48).clamp(162., 300.)
        } else {
            h
        };
        ui.horizontal_top(|ui| {
            // 分隔线默认撑满可用高度，窄栏需给下方筛选和结果保留空间。
            ui.set_height(height);
            header(ui, report, height);
            if !narrow {
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    chosen =
                        report.list(ui, selected, &mut self.query, &mut self.only_culled, stale);
                });
            }
        });
        if narrow {
            ui.separator();
            chosen = report.list(ui, selected, &mut self.query, &mut self.only_culled, stale);
        }
        chosen
    }
}

impl EditorApp<'_> {
    pub(super) fn visibility_panel(&mut self, ui: &mut Ui) {
        let zoomed = self.windows.maximized();
        let desired = ui.available_height().max(if ui.available_width() < 840. {
            390.
        } else {
            216.
        });
        let mut choose = None;
        egui::ScrollArea::vertical()
            .id_salt("visibility-outer")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_height(desired);
                choose = self.occlusion.draw(ui, &self.state, zoomed);
            });
        if let Some(id) = choose {
            self.show_tree();
            self.reveal_object(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn occlusion_window_exact_id_avoids_longer_numbers() {
        let state = EditorState::demo();
        let view = ViewVisibility {
            instances: [16, 160, 161]
                .map(|id| xgc_render::InstanceVisibility {
                    entity: EntityId::from_raw(id),
                    position: [0.; 3],
                    group: None,
                    culled: false,
                    shadow_culled: 0,
                })
                .into(),
            groups: 0,
            shadow_passes: 0,
            culled: 0,
            shadow_culled: 0,
            draw_calls: 1,
            eye: [0.; 3],
        };
        let mut report = Report::new(&state, view);
        let mut query = "#16".to_owned();
        let _ = egui::Context::default().run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                report.list(ui, None, &mut query, &mut false, false);
            });
        });
        assert_eq!(report.rows, [0]);
    }
}

#[test]
fn capture_source_visibility_never_reuses_a_previous_play_session() {
    let mut state = EditorState::new(xgc_world::World::new());
    let mut visibility = Occlusion::default();
    state.play(Default::default()).unwrap();
    visibility.finish(
        &state,
        Some(VisibilityCapture {
            scene: Some(ViewVisibility {
                instances: vec![],
                groups: 0,
                shadow_passes: 0,
                culled: 0,
                shadow_culled: 0,
                draw_calls: 0,
                eye: [0.; 3],
            }),
            game: None,
        }),
    );
    visibility.sync(&state);
    assert!(visibility.sample.is_some());
    state.stop();
    state.play(Default::default()).unwrap();
    visibility.sync(&state);
    assert!(
        visibility.sample.is_none(),
        "旧可见性采样被当成本次渲染结果"
    );
}
