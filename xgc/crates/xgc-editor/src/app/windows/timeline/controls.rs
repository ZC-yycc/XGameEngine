//! 窗口只保留播放头和当前轨道。关键帧始终从选中对象的本次快照读回。
use super::super::{BLUE, BORDER, FIELD, GREEN, INK};
use super::{egui, Camera, CameraCut, CutsceneTracks, Preview, Ui, World, GOLD, MUTED};
use egui::{pos2, vec2, Align2, FontId, Rect, Sense, Stroke};
use xgc_world::{BurstCue, EventCue, GlobalTransform, Name, ParticleEmitter, MAX_PARTICLES_LIMIT};

#[derive(Default)]
pub(super) struct Controls {
    camera: Option<u64>,
    emitter: Option<u64>,
    lane: usize,
    selected: usize,
}

fn choices<T: xgc_world::Component>(world: &World) -> Vec<(u64, String)> {
    let mut rows = Vec::new();
    world.for_each2::<T, GlobalTransform>(|k, _, _| {
        if let Some(id) = world.entity(k) {
            let name = world.get::<Name>(k).map_or("", |name| name.value.as_str());
            rows.push((
                id.raw(),
                format!("#{}  {name}", id.raw()).trim_end().to_owned(),
            ));
        }
    });
    rows.sort_by_key(|r| r.0);
    rows
}
fn picker(ui: &mut Ui, label: &str, rows: &[(u64, String)], id: &mut Option<u64>) {
    if id.is_none() {
        *id = rows.first().map(|r| r.0);
    }
    let current = rows.iter().find(|r| Some(r.0) == *id);
    egui::ComboBox::from_id_salt(label)
        .width(138.)
        .selected_text(current.map_or(label, |r| r.1.as_str()))
        .show_ui(ui, |ui| {
            for (i, title) in rows {
                ui.selectable_value(id, Some(*i), title);
            }
        });
}

impl Controls {
    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        c: &mut CutsceneTracks,
        frame: &mut u32,
        world: &World,
        preview: &mut Option<Box<Preview>>,
    ) -> bool {
        let mut edit = false;
        let old = *frame;
        let mut seek = false;
        let end = c.length.saturating_sub(1);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            if ui
                .add_enabled(*frame > 0, egui::Button::new("Previous Frame"))
                .clicked()
            {
                *frame -= 1;
            }
            if ui
                .add_enabled(*frame < end, egui::Button::new("Next Frame"))
                .clicked()
            {
                *frame += 1;
            }
            ui.colored_label(MUTED, "Frame");
            ui.add(egui::DragValue::new(frame).range(0..=end));
            ui.colored_label(MUTED, "Length");
            let min = c
                .cameras
                .iter()
                .map(|k| k.frame)
                .chain(c.events.iter().map(|k| k.frame))
                .chain(c.bursts.iter().map(|k| k.frame))
                .max()
                .unwrap_or(0)
                .saturating_add(1);
            if ui
                .add(egui::DragValue::new(&mut c.length).range(min..=u32::MAX))
                .changed()
            {
                *frame = (*frame).min(c.length - 1);
                edit = true;
            }
            ui.colored_label(
                MUTED,
                format!("{:.2} s", *frame as f64 * f64::from(xgc_sim::FIXED_DT)),
            );
        });
        let cameras = choices::<Camera>(world);
        let emitters = choices::<ParticleEmitter>(world);
        let current = c.cameras.iter().position(|k| k.frame == *frame);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            picker(ui, "Camera", &cameras, &mut self.camera);
            let camera = self.camera.filter(|id| cameras.iter().any(|r| r.0 == *id));
            let changed =
                camera.is_some() && current.is_none_or(|i| Some(c.cameras[i].camera) != camera);
            if ui
                .add_enabled(
                    changed,
                    egui::Button::new(if current.is_some() {
                        "Replace Cut"
                    } else {
                        "Add Cut"
                    }),
                )
                .clicked()
            {
                let cut = CameraCut {
                    frame: *frame,
                    camera: camera.unwrap(),
                };
                if let Some(i) = current {
                    c.cameras[i] = cut;
                } else {
                    c.cameras.push(cut);
                    c.cameras.sort_by_key(|k| k.frame);
                }
                self.lane = 0;
                edit = true;
            }
            ui.separator();
            picker(ui, "Emitter", &emitters, &mut self.emitter);
            let valid = self
                .emitter
                .filter(|id| emitters.iter().any(|r| r.0 == *id));
            if ui
                .add_enabled(valid.is_some(), egui::Button::new("Add Burst"))
                .on_disabled_hover_text("Add a particle emitter with a world transform")
                .clicked()
            {
                self.selected = c.bursts.iter().filter(|k| k.frame == *frame).count();
                c.bursts.push(BurstCue {
                    frame: *frame,
                    emitter: valid.unwrap(),
                    count: 12,
                });
                c.bursts.sort_by_key(|k| k.frame);
                self.lane = 1;
                edit = true;
            }
            if ui.button("Add Event").clicked() {
                self.selected = c.events.iter().filter(|k| k.frame == *frame).count();
                c.events.push(EventCue {
                    frame: *frame,
                    name: format!("Event {}", c.events.len() + 1),
                    on_skip: false,
                });
                c.events.sort_by_key(|k| k.frame);
                self.lane = 2;
                edit = true;
            }
        });
        let keys = [
            c.cameras
                .iter()
                .map(|k| (k.frame, format!("#{}", k.camera)))
                .collect::<Vec<_>>(),
            c.bursts
                .iter()
                .map(|k| (k.frame, format!("{} × #{}", k.count, k.emitter)))
                .collect(),
            c.events.iter().map(|k| (k.frame, k.name.clone())).collect(),
        ];
        let (rect, r) =
            ui.allocate_exact_size(vec2(ui.available_width(), 102.), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 3., FIELD);
        let left = rect.left() + 95.;
        let wide = (rect.width() - 122.).max(1.);
        let x = |i: u32| left + wide * (i as f64 / end.max(1) as f64) as f32;
        let font = FontId::proportional(12.);
        let rows = ["Camera", "Particles", "Events"];
        let colors = [BLUE, GREEN, GOLD];
        for i in 0..=5 {
            let n = (end as f64 * i as f64 / 5.).round() as u32;
            if i != 0 && end < 5 && i != 5 {
                continue;
            }
            p.text(
                pos2(x(n), rect.top() + 4.),
                Align2::CENTER_TOP,
                n.to_string(),
                font.clone(),
                MUTED,
            );
            p.vline(x(n), rect.y_range(), Stroke::new(1., BORDER));
        }
        if let Some(pt) = r
            .interact_pointer_pos()
            .filter(|_| r.clicked() || r.dragged() || r.drag_stopped())
        {
            let lane = ((pt.y - rect.top() - 21.) / 27.).floor();
            *frame = (((pt.x - left) / wide).clamp(0., 1.) as f64 * end as f64).round() as u32;
            if (0.0..3.).contains(&lane) {
                self.lane = lane as usize;
                if let Some((n, _)) = keys[self.lane]
                    .iter()
                    .min_by(|a, b| (x(a.0) - pt.x).abs().total_cmp(&(x(b.0) - pt.x).abs()))
                    .filter(|k| (x(k.0) - pt.x).abs() <= 8.)
                {
                    *frame = *n;
                }
            }
            seek = true;
        }
        if *frame != old || seek {
            self.selected = 0;
            if c.validate(world).is_ok() {
                let p = preview.get_or_insert_with(|| Box::new(Preview::new(world.revision())));
                p.running = false;
                p.last = None;
            }
        }
        for (j, row) in keys.iter().enumerate() {
            let top = rect.top() + 21. + j as f32 * 27.;
            let y = top + 13.;
            p.hline(rect.x_range(), top, Stroke::new(1., BORDER));
            p.text(
                pos2(rect.left() + 6., y),
                Align2::LEFT_CENTER,
                rows[j],
                font.clone(),
                if j == self.lane { INK } else { MUTED },
            );
            for (i, (f, name)) in row.iter().enumerate() {
                let right = row.get(i + 1).map_or(rect.right(), |k| x(k.0)) - 7.;
                let center = pos2(x(*f), y);
                if j == 0 && right > center.x {
                    p.line_segment([center, pos2(right, y)], Stroke::new(2., BLUE));
                }
                p.circle(
                    center,
                    5.,
                    colors[j],
                    Stroke::new(1., if *f == *frame { INK } else { FIELD }),
                );
                if right > center.x + 24. {
                    let clip =
                        Rect::from_min_max(pos2(center.x + 7., top + 2.), pos2(right, top + 25.));
                    let pen = p.with_clip_rect(clip.intersect(p.clip_rect()));
                    let text = pen.text(
                        clip.left_center(),
                        Align2::LEFT_CENTER,
                        name,
                        font.clone(),
                        INK,
                    );
                    if j == 0 {
                        pen.rect_filled(text.expand(2.), 2., FIELD);
                        pen.text(
                            clip.left_center(),
                            Align2::LEFT_CENTER,
                            name,
                            font.clone(),
                            INK,
                        );
                    }
                }
            }
        }
        p.vline(x(*frame), rect.y_range(), Stroke::new(1., GOLD));
        let indices: Vec<_> = keys[self.lane]
            .iter()
            .enumerate()
            .filter_map(|(i, k)| (k.0 == *frame).then_some(i))
            .collect();
        self.selected = self.selected.min(indices.len().saturating_sub(1));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            if indices.len() > 1
                && ui
                    .button(format!("Key {} / {}", self.selected + 1, indices.len()))
                    .on_hover_text("Cycle keys at this frame")
                    .clicked()
            {
                self.selected = (self.selected + 1) % indices.len();
            }
            if let Some(&i) = indices.get(self.selected) {
                match self.lane {
                    0 => {
                        ui.colored_label(MUTED, format!("Camera #{}", c.cameras[i].camera));
                    }
                    1 => {
                        let b = &mut c.bursts[i];
                        ui.colored_label(MUTED, format!("Emitter #{}   Count", b.emitter));
                        edit |= ui
                            .add(egui::DragValue::new(&mut b.count).range(1..=MAX_PARTICLES_LIMIT))
                            .changed();
                    }
                    _ => {
                        let e = &mut c.events[i];
                        edit |= ui
                            .add(egui::TextEdit::singleline(&mut e.name).desired_width(160.))
                            .changed();
                        edit |= ui
                            .checkbox(&mut e.on_skip, "Fire on Skip")
                            .on_hover_text("Dispatch once on an early skip if not yet reached")
                            .changed();
                    }
                }
                if ui
                    .add_enabled(
                        self.lane != 0 || *frame != 0,
                        egui::Button::new("Remove Key"),
                    )
                    .clicked()
                {
                    match self.lane {
                        0 => {
                            c.cameras.remove(i);
                        }
                        1 => {
                            c.bursts.remove(i);
                        }
                        _ => {
                            c.events.remove(i);
                        }
                    }
                    edit = true;
                }
            } else {
                ui.colored_label(MUTED, "Drag to scrub. Click a key to edit it.");
            }
        });
        edit
    }
}
