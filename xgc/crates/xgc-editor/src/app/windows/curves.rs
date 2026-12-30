//! 曲线与发射器原文共用一个配置。文本暂存与选中对象分离，源对象已删除时仍能复制原文。
use super::{egui, EditorApp, Tab, Ui, GOLD, MUTED};
use xgc_world::ParticleEmitter;

use super::{AXES, BLUE, BORDER, FIELD, INK};
use egui::{pos2, vec2, Align2, FontId, Rect, Sense, Stroke};
use xgc_base::EntityId;
use xgc_world::{Name, ParticleConfig, ParticleKey};

struct Grab {
    index: usize,
    ceiling: f32,
    area: Rect,
    revision: u64,
}

#[derive(Default)]
pub(super) struct Panel {
    target: Option<(Option<String>, EntityId)>,
    cursor: Option<f32>,
    channel: usize,
    grab: Option<Grab>,
    #[cfg(test)]
    pub(in crate::app) area: Option<Rect>,
}

const CHANNELS: [&str; 5] = ["Radius", "Opacity", "Red", "Green", "Blue"];
fn value(k: &mut ParticleKey, channel: usize) -> &mut f32 {
    match channel {
        0 => &mut k.size,
        1 => &mut k.color[3],
        n => &mut k.color[n - 2],
    }
}
fn read(mut key: ParticleKey, channel: usize) -> f32 {
    *value(&mut key, channel)
}
fn limit(channel: usize) -> f32 {
    match channel {
        0 => 1e4,
        1 => 1.,
        _ => 64.,
    }
}
fn age_range(c: &ParticleConfig, i: usize) -> std::ops::RangeInclusive<f32> {
    let lo = i.checked_sub(1).map_or(0., |j| c.keys[j].age);
    let hi = c.keys.get(i + 1).map_or(1., |key| key.age);
    // 鼠标拖动至少留千分之一寿命。手写的更密集节点也允许留在原位。
    let age = c.keys[i].age;
    (lo + 0.001).min(age)..=(hi - 0.001).max(age)
}

impl EditorApp<'_> {
    pub(in crate::app) fn cancel_curve_drag(&mut self) -> bool {
        self.windows.visible(Tab::Curves) && self.windows.curves.grab.take().is_some()
    }

    pub(in crate::app) fn particle_ready(&mut self) -> bool {
        if self.windows.particle_draft.is_none() {
            return true;
        }
        self.open_tab(Tab::Curves);
        self.status = Some("Apply or cancel the particle draft first".into());
        false
    }

    pub(in crate::app) fn curve_button(&mut self, ui: &mut Ui) {
        if ui
            .button("Edit Curves")
            .on_hover_text("Edit radius and color over particle lifetime")
            .clicked()
        {
            self.open_tab(Tab::Curves);
        }
    }

    fn recover_particle(&mut self, ui: &mut Ui) -> bool {
        let Some(draft) = &self.windows.particle_draft else {
            return false;
        };
        let id = draft.entity;
        let world = self.state.world();
        let exists = world
            .key(id)
            .and_then(|key| world.get::<ParticleEmitter>(key))
            .is_some();
        let mut locate = false;
        let mut discard = false;
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(GOLD, format!("Raw draft   #{}", id.raw()));
            locate = ui
                .add_enabled(exists, egui::Button::new("Return to Emitter"))
                .on_hover_text("Select the emitter and reveal its configuration in Inspector")
                .clicked();
            if ui.button("Copy Draft").clicked() {
                ui.ctx().copy_text(draft.text.clone());
            }
            discard = ui.button("Cancel Draft").clicked();
        });
        if !exists {
            ui.colored_label(
                GOLD,
                "Emitter missing. Undo its removal or copy the draft before canceling.",
            );
        } else {
            ui.colored_label(
                MUTED,
                "Apply or cancel the raw configuration in Inspector to edit curves.",
            );
        }
        if locate && self.name_ready() {
            if self.state.inspector_pin().is_some_and(|pin| pin != id) {
                self.state.toggle_inspector_pin();
            }
            self.state.select(Some(id));
            self.field_query = "config".into();
            self.reveal_component = Some((id, "particle.emitter".into()));
            self.windows.hide_tool(Tab::Curves);
            self.show_inspector();
        }
        if discard {
            self.windows.particle_draft = None;
        }
        true
    }

    pub(super) fn curve_panel(&mut self, ui: &mut Ui) {
        if self.state.is_playing() {
            self.windows.curves.grab = None;
            ui.colored_label(MUTED, "Stop Play to edit particle curves.");
            return;
        }
        if self.recover_particle(ui) {
            self.windows.curves.grab = None;
            return;
        }
        let world = self.state.world();
        let target = self.state.selected().and_then(|id| {
            let key = world.key(id)?;
            Some((
                id,
                world.get::<ParticleEmitter>(key)?,
                world.get::<Name>(key),
            ))
        });
        let Some((id, emitter, name)) = target else {
            self.windows.curves = Panel::default();
            ui.colored_label(MUTED, "Select one particle emitter in Hierarchy.");
            return;
        };
        let title = name.map_or("Emitter", |n| n.value.as_str()).to_string();
        let Ok(mut c) = ParticleConfig::parse_for_edit(&emitter.config) else {
            self.windows.curves.grab = None;
            ui.colored_label(
                GOLD,
                "Fix the raw configuration in Inspector before editing curves.",
            );
            return;
        };
        // 起始色是独立反射字段。绘图采用生效值，序列化时只替换关键帧。
        let start = c.start_color;
        c.start_color = emitter.resolved().start_color;
        let revision = world.revision();
        let target = (self.state.current_scene().map(str::to_owned), id);
        let panel = &mut self.windows.curves;
        if panel.target.as_ref() != Some(&target) {
            *panel = Panel {
                target: Some(target),
                ..Default::default()
            };
        }
        let own_preview = self.windows.maximized()
            || (!self.windows.visible(Tab::Inspector)
                && (!self.windows.home(Tab::Inspector)
                    || self.windows.active(super::Zone::Right).is_some()))
            || self.state.inspected() != Some(id);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if own_preview {
                    self.particle_controls(ui);
                }
                let edit = ui
                    .push_id(id, |ui| {
                        self.windows.curves.draw(ui, &title, id, &mut c, revision)
                    })
                    .inner;
                if edit {
                    c.start_color = start;
                    self.write_curve(ui, id, &c);
                    ui.ctx().request_repaint();
                }
            });
    }
}

impl Panel {
    fn draw(
        &mut self,
        ui: &mut Ui,
        title: &str,
        id: EntityId,
        c: &mut ParticleConfig,
        revision: u64,
    ) -> bool {
        let mut edit = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.strong(format!("#{}", id.raw()));
            ui.add_sized([118., 22.], egui::Label::new(title).truncate())
                .on_hover_text(title);
            ui.separator();
            for (i, label) in CHANNELS.iter().enumerate() {
                if ui.selectable_value(&mut self.channel, i, *label).clicked() {
                    self.grab = None;
                }
            }
        });
        let ch = self.channel;
        let mut age = self.cursor.unwrap_or(0.5);
        let index = c.keys.iter().position(|k| k.age == age);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let prev = c.keys.iter().rev().find(|k| k.age < age);
            let next = c.keys.iter().find(|k| k.age > age);
            if ui
                .add_enabled(prev.is_some(), egui::Button::new("Previous"))
                .clicked()
            {
                age = prev.unwrap().age;
            }
            if ui
                .add_enabled(next.is_some(), egui::Button::new("Next"))
                .clicked()
            {
                age = next.unwrap().age;
            }
            if ui
                .add_enabled(
                    index.is_none() && age > 0. && age < 1.,
                    egui::Button::new("Add Key"),
                )
                .on_hover_text("Insert the current radius and color at the cursor")
                .clicked()
            {
                let k = c.appearance_at(age);
                c.keys.insert(c.keys.partition_point(|v| v.age < age), k);
                edit = true;
            }
            if ui
                .add_enabled(index.is_some(), egui::Button::new("Remove Key"))
                .clicked()
            {
                c.keys.remove(index.unwrap());
                edit = true;
            }
            ui.separator();
            let count = c.keys.len();
            ui.colored_label(
                MUTED,
                if count == 1 {
                    "1 key".to_owned()
                } else {
                    format!("{count} keys")
                },
            );
            if ui.max_rect().width() >= 670. {
                ui.separator();
                ui.colored_label(MUTED, "Click to set time. Drag a key to edit. Esc cancels.");
            }
        });
        self.cursor = Some(age);
        let active = c.keys.iter().position(|k| k.age == age);
        let mut k = c.appearance_at(age);
        let range = active.map_or(0.0..=1., |i| age_range(c, i));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            ui.colored_label(MUTED, "Lifetime");
            let mut t = k.age * 100.;
            if ui
                .add(
                    egui::DragValue::new(&mut t)
                        .speed(0.1)
                        .range(0.0..=100.)
                        .max_decimals(4)
                        .suffix("%"),
                )
                .changed()
            {
                k.age = (t / 100.).clamp(*range.start(), *range.end());
                self.cursor = Some(k.age);
                if let Some(i) = active {
                    c.keys[i].age = k.age;
                    edit = true;
                }
            }
            ui.separator();
            ui.colored_label(MUTED, CHANNELS[ch]);
            let suffix = if ch == 0 { " m" } else { "" };
            let v = egui::DragValue::new(value(&mut k, ch))
                .range(0.0..=limit(ch))
                .speed(0.005)
                .min_decimals(3)
                .suffix(suffix);
            if ui
                .add_enabled(active.is_some(), v)
                .on_disabled_hover_text("Select or add a key. Set endpoints in Inspector.")
                .changed()
            {
                if let Some(i) = active {
                    c.keys[i] = k;
                    edit = true;
                }
            }
            if let Some(i) = active {
                ui.colored_label(GOLD, format!("Key {}", i + 1));
            } else {
                ui.colored_label(MUTED, "Sample");
            }
        });
        edit | self.chart(ui, c, revision)
    }

    fn chart(&mut self, ui: &mut Ui, c: &mut ParticleConfig, revision: u64) -> bool {
        let ch = self.channel;
        let first = c.appearance_at(0.);
        let last = c.appearance_at(1.);
        let max = |c: &ParticleConfig| {
            let v = c
                .keys
                .iter()
                .copied()
                .chain([first, last])
                .map(|k| read(k, ch))
                .fold(0., f32::max);
            if ch == 1 {
                1.
            } else {
                (v * 1.35)
                    .max(if ch == 0 { 0.25 } else { 1. })
                    .min(limit(ch))
            }
        };
        let height = ui.available_height().max(123.);
        let (rect, r) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let plot = Rect::from_min_max(rect.min + vec2(65., 10.), rect.max - vec2(18., 23.));
        #[cfg(test)]
        {
            self.area = Some(plot);
        }
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 3., FIELD);
        use crate::app::clicks::{plot_gesture, PlotPhase};
        let hit = plot_gesture(&r);
        if hit.is_none()
            || self.grab.as_ref().is_some_and(|g| {
                g.revision != revision || g.area != plot || g.index >= c.keys.len()
            })
        {
            self.grab = None;
        }
        let ceiling = self.grab.as_ref().map_or_else(|| max(c), |g| g.ceiling);
        let xy = |k: ParticleKey| {
            pos2(
                plot.left() + k.age * plot.width(),
                plot.bottom() - read(k, ch) / ceiling * plot.height(),
            )
        };
        let unit = |x: f32| ((x - plot.left()) / plot.width()).clamp(0., 1.);
        let nearest = |pos: egui::Pos2| {
            c.keys
                .iter()
                .enumerate()
                .map(|(i, k)| (i, xy(*k).distance(pos)))
                .filter(|(_, d)| *d <= 10.)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        };
        let mut commit = false;
        if let Some(hit) = hit {
            let pos = hit.pos;
            if ui.input(|i| i.pointer.primary_pressed()) {
                self.grab = nearest(hit.origin).map(|index| Grab {
                    index,
                    revision,
                    area: plot,
                    ceiling,
                });
            }
            if hit.phase == PlotPhase::Click {
                self.cursor = Some(nearest(pos).map_or_else(|| unit(pos.x), |i| c.keys[i].age));
            } else if let Some(g) = &self.grab {
                if matches!(hit.phase, PlotPhase::Drag | PlotPhase::Release) {
                    let bounds = age_range(c, g.index);
                    let k = &mut c.keys[g.index];
                    k.age = unit(pos.x).clamp(*bounds.start(), *bounds.end());
                    *value(k, ch) =
                        ((plot.bottom() - pos.y) / plot.height()).clamp(0., 1.) * ceiling;
                    if hit.phase == PlotPhase::Release {
                        self.cursor = Some(k.age);
                        commit = true;
                    }
                }
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.grab = None;
        }
        let age = self
            .grab
            .as_ref()
            .map_or(self.cursor.unwrap_or(0.5), |g| c.keys[g.index].age);
        for i in 0..=4 {
            let t = i as f32 / 4.;
            let x = plot.left() + plot.width() * t;
            let y = plot.bottom() - plot.height() * t;
            p.vline(x, plot.y_range(), Stroke::new(1., BORDER));
            p.hline(plot.x_range(), y, Stroke::new(1., BORDER));
            p.text(
                pos2(x, plot.bottom() + 5.),
                Align2::CENTER_TOP,
                format!("{}%", i * 25),
                FontId::proportional(11.),
                MUTED,
            );
            p.text(
                pos2(plot.left() - 8., y),
                Align2::RIGHT_CENTER,
                format!("{:.3}", ceiling * t),
                FontId::proportional(11.),
                MUTED,
            );
        }
        let color = match ch {
            0 => BLUE,
            1 => INK,
            _ => AXES[ch - 2],
        };
        let mut a = xy(first);
        for k in c.keys.iter().copied().chain([last]) {
            p.line_segment([a, xy(k)], Stroke::new(2., color));
            a = xy(k);
        }
        let sample = xy(c.appearance_at(age));
        p.vline(sample.x, plot.y_range(), Stroke::new(1., GOLD));
        for k in [first, last] {
            p.rect_filled(Rect::from_center_size(xy(k), vec2(7., 7.)), 1., MUTED);
        }
        for k in &c.keys {
            let selected = k.age == age;
            p.circle(
                xy(*k),
                if selected { 6. } else { 5. },
                if selected { GOLD } else { FIELD },
                Stroke::new(2., if selected { INK } else { color }),
            );
        }
        if !c.keys.iter().any(|k| k.age == age) {
            p.circle_stroke(sample, 4., Stroke::new(2., GOLD));
        }
        if let Some(pos) = r.hover_pos() {
            let k = c.appearance_at(unit(pos.x));
            r.on_hover_text(format!(
                "Lifetime {:.2}%    {} {:.4}\nSet endpoints in Inspector",
                k.age * 100.,
                CHANNELS[ch],
                read(k, ch)
            ));
        }
        commit
    }
}
