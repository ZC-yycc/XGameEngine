//! 轨道按 glTF 通道索引定位。同名节点不共享选择，曲线使用模型实际的插值器。
use super::*;
use eframe::egui::{pos2, Align2, Rect, Stroke};
use xgc_render::AnimationPath;
use xgc_world::{root_motion_delta, MotionSpan, RootMotion, RootMotionSet};

#[derive(Default)]
pub(super) struct Sheet {
    pub curves: bool,
    filter: String,
    selected: usize,
    weight: usize,
    motion: Option<RootMotionSet>,
}

struct Track<'a> {
    index: usize,
    label: String,
    interpolation: &'static str,
    times: &'a [f32],
    weights: usize,
}

fn tracks<'a>(set: &AnimationSet, clip: &'a AnimationClip) -> Vec<Track<'a>> {
    let label = |node: usize, kind: &str| {
        let name = set.nodes.get(node).map_or("", |n| n.name.as_str());
        format!("#{node} {name}   {kind}")
    };
    clip.channels()
        .iter()
        .enumerate()
        .map(|(index, c)| Track {
            index,
            label: label(c.node, c.path.name()),
            interpolation: c.interpolation.name(),
            times: &c.times,
            weights: 0,
        })
        .chain(clip.weights.iter().enumerate().map(|(i, c)| Track {
            index: i + clip.channels().len(),
            label: label(c.node, "weights"),
            interpolation: c.interpolation.name(),
            times: &c.times,
            weights: c.target_count,
        }))
        .collect()
}

impl Track<'_> {
    fn sample(&self, clip: &AnimationClip, time: f32, weight: usize) -> Option<([f32; 4], usize)> {
        if let Some(c) = clip.channels().get(self.index) {
            let n = if c.path == AnimationPath::Rotation {
                4
            } else {
                3
            };
            Some((clip.sample_channel(self.index, time)?, n))
        } else {
            let v = clip.sample_weights(self.index - clip.channels().len(), time)?;
            Some(([*v.get(weight)?, 0., 0., 0.], 1))
        }
    }
}

impl Sheet {
    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        set: &AnimationSet,
        clip: &AnimationClip,
        animator: Option<&Animator>,
        time: f32,
    ) -> Option<f32> {
        let mut seek = None;
        let all = tracks(set, clip);
        let width = (ui.available_width() * 0.27).clamp(130., 240.);
        let end = clip.duration;
        ui.horizontal(|ui| {
            ui.allocate_ui(vec2(width, 24.), |ui| {
                search(ui, &mut self.filter, "Filter tracks");
            });
            let hit = if self.curves {
                None
            } else {
                ruler(ui, end, time)
            };
            if let Some(t) = hit {
                seek = Some(t);
            }
        });
        let filter = self.filter.trim().to_lowercase();
        let visible: Vec<_> = all
            .iter()
            .filter(|r| filter.is_empty() || r.label.to_lowercase().contains(&filter))
            .collect();
        let selected = visible
            .iter()
            .copied()
            .find(|r| r.index == self.selected)
            .or_else(|| visible.first().copied());
        if let Some(track) = selected {
            self.selected = track.index;
            self.weight = self.weight.min(track.weights.saturating_sub(1));
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    MUTED,
                    format!("{} keys   {}", track.times.len(), track.interpolation),
                );
                if track.weights > 1 {
                    ui.add(
                        egui::DragValue::new(&mut self.weight)
                            .prefix("Target ")
                            .range(0..=track.weights - 1),
                    );
                }
                if let Some((v, n)) = track.sample(clip, time, self.weight) {
                    for i in 0..n {
                        let label = if n == 1 {
                            "Weight"
                        } else {
                            ["X", "Y", "Z", "W"][i]
                        };
                        ui.colored_label(AXES[i], format!("{label} {:.3}", v[i]));
                    }
                }
            });
            if self.curves {
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("curve-track")
                        .selected_text(&track.label)
                        .width(ui.available_width().min(320.))
                        .truncate()
                        .show_ui(ui, |ui| {
                            for t in &visible {
                                ui.selectable_value(&mut self.selected, t.index, &t.label);
                            }
                        });
                });
                if let Some(t) = ruler(ui, end, time) {
                    seek = Some(t);
                }
                if let Some(t) = curve(ui, track, clip, self.weight, time) {
                    seek = Some(t);
                }
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("tracks")
                    .max_height((ui.available_height() - 4.).max(90.))
                    .auto_shrink([false, true])
                    .show_rows(ui, 22., visible.len(), |ui, range| {
                        for row in range {
                            let t = visible[row];
                            ui.horizontal(|ui| {
                                if ui
                                    .add_sized(
                                        [width, 22.],
                                        egui::Button::new(&t.label)
                                            .truncate()
                                            .selected(self.selected == t.index)
                                            .frame(false),
                                    )
                                    .on_hover_text(&t.label)
                                    .clicked()
                                {
                                    self.selected = t.index;
                                    self.weight = 0;
                                }
                                let (area, hit) = lane(ui, 22., end, time);
                                for &key in t.times.iter().filter(|x| x.is_finite()) {
                                    let point = pos2(at(area, end, key), area.center().y);
                                    let color = if t.index == self.selected {
                                        BLUE
                                    } else {
                                        MUTED
                                    };
                                    ui.painter().add(egui::Shape::convex_polygon(
                                        vec![
                                            point - vec2(3., 0.),
                                            point - vec2(0., 4.),
                                            point + vec2(3., 0.),
                                            point + vec2(0., 4.),
                                        ],
                                        color,
                                        Stroke::NONE,
                                    ));
                                }
                                if let Some(hit) = hit {
                                    self.selected = t.index;
                                    seek = Some(nearest(t.times, hit, end, area.width()));
                                }
                            });
                        }
                    });
            }
        } else {
            ui.colored_label(MUTED, "No matching tracks");
        }
        if let Some(a) = animator {
            if !a.root_motion.trim().is_empty() {
                let delta = RootMotion::parse(&a.root_motion).and_then(|m| {
                    let span = MotionSpan {
                        clip: &clip.name,
                        from: 0.,
                        to: time,
                        looping: false,
                    };
                    root_motion_delta(
                        self.motion.get_or_insert_with(|| set.root_motion_set()),
                        &m,
                        span,
                        None,
                    )
                });
                if let Some([x, y, z]) = delta {
                    ui.label(format!("Local root motion   {x:.3}   {y:.3}   {z:.3}"));
                } else {
                    ui.colored_label(GOLD, "Root track unavailable for this clip");
                }
            }
            if !a.events.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(MUTED, "Animator events")
                        .on_hover_text("Shared by all clips on this object");
                    for event in &a.events {
                        if ui
                            .add_enabled(
                                (0. ..=end).contains(&event.time),
                                egui::Button::new(format!("{}   {:.3} s", event.name, event.time)),
                            )
                            .on_hover_text("Seek without dispatching the event")
                            .clicked()
                        {
                            seek = Some(event.time);
                        }
                    }
                });
            }
        }
        seek
    }
}

fn nearest(keys: &[f32], value: f32, end: f32, width: f32) -> f32 {
    keys.iter()
        .copied()
        .filter(|t| (0. ..=end).contains(t))
        .min_by(|a, b| (a - value).abs().total_cmp(&(b - value).abs()))
        .filter(|t| (*t - value).abs() * width <= 5. * end)
        .unwrap_or(value)
}

fn at(rect: Rect, end: f32, t: f32) -> f32 {
    rect.left() + rect.width() * (t / end).clamp(0., 1.)
}

fn lane(ui: &mut Ui, height: f32, end: f32, time: f32) -> (Rect, Option<f32>) {
    let (rect, r) = ui.allocate_exact_size(
        vec2(ui.available_width().max(26.), height),
        egui::Sense::click_and_drag(),
    );
    ui.painter().rect_filled(rect, 2., FIELD);
    let area = rect.shrink2(vec2(6., 1.));
    let x = at(area, end, time);
    ui.painter()
        .vline(x, area.y_range(), Stroke::new(1.5, GOLD));
    let seconds = |x: f32| ((x - area.left()) / area.width()).clamp(0., 1.) * end;
    if r.hovered() {
        if let Some(p) = r.hover_pos() {
            r.clone().on_hover_text(format!("{:.3} s", seconds(p.x)));
        }
    }
    let seek = if r.clicked() || r.dragged() {
        r.interact_pointer_pos().map(|p| seconds(p.x))
    } else {
        None
    };
    (area, seek)
}

fn ruler(ui: &mut Ui, end: f32, time: f32) -> Option<f32> {
    let (area, hit) = lane(ui, 24., end, time);
    let divisions = (area.width() / 66.).floor().clamp(1., 12.) as u32;
    for i in 0..=divisions {
        let t = end * i as f32 / divisions as f32;
        let x = at(area, end, t);
        let align = if i == divisions {
            Align2::RIGHT_CENTER
        } else {
            Align2::LEFT_CENTER
        };
        ui.painter().text(
            pos2(x, area.center().y),
            align,
            format!("{t:.2}"),
            egui::TextStyle::Small.resolve(ui.style()),
            MUTED,
        );
    }
    hit
}

fn curve(
    ui: &mut Ui,
    track: &Track<'_>,
    clip: &AnimationClip,
    weight: usize,
    time: f32,
) -> Option<f32> {
    let height = ui.available_height().clamp(110., 300.);
    let (rect, hit) = lane(ui, height, clip.duration, time);
    let rect = rect.shrink2(vec2(0., 8.));
    let count = (rect.width() as usize).clamp(8, 512);
    let mut lines: [Vec<egui::Pos2>; 4] = Default::default();
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for i in 0..=count {
        let t = i as f32 / count as f32 * clip.duration;
        let Some((v, n)) = track.sample(clip, t, weight) else {
            continue;
        };
        for j in 0..n {
            if v[j].is_finite() {
                lo = lo.min(v[j]);
                hi = hi.max(v[j]);
                lines[j].push(pos2(at(rect, clip.duration, t), v[j]));
            }
        }
    }
    if lo > hi {
        ui.colored_label(GOLD, "Cannot sample this track");
        return hit;
    }
    let painter = ui.painter_at(rect.expand(5.));
    for i in 1..4 {
        let y = rect.top() + rect.height() * i as f32 / 4.;
        painter.hline(rect.x_range(), y, Stroke::new(1., BAR));
    }
    for &k in track.times.iter().filter(|t| t.is_finite()) {
        let x = at(rect, clip.duration, k);
        painter.vline(x, rect.y_range(), Stroke::new(0.6, BAR));
    }
    for (mut points, color) in lines.into_iter().zip(AXES) {
        if points.is_empty() {
            continue;
        }
        for p in &mut points {
            p.y = if hi == lo {
                rect.center().y
            } else {
                rect.bottom() - (p.y - lo) / (hi - lo) * rect.height()
            };
        }
        ui.painter()
            .add(egui::Shape::line(points, Stroke::new(1.5, color)));
    }
    hit.map(|v| nearest(track.times, v, clip.duration, rect.width()))
}
