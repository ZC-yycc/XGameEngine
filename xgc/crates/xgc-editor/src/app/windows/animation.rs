//! 独立剪辑预览。模型只读，作者可绑定剪辑、修改实体的事件表，不创建运行世界。
use crate::{
    app::{resource_picker::geometry, theme::*},
    EditorState,
};
use eframe::egui::{self, vec2, TextureHandle, Ui};
use xgc_base::EntityId;
use xgc_render::{AnimationClip, AnimationSet, Mesh, MeshCache};
use xgc_world::{Animator, MeshRenderer, Name};
mod events;
mod sheet;
mod transform;

const FPS: f32 = 60.;

#[derive(Default)]
pub(super) struct Panel {
    source: Option<Box<Source>>,
    draft: Option<Box<events::Draft>>,
    transforms: transform::Panel,
}

struct Source {
    id: EntityId,
    scene: Option<String>,
    model: String,
    cache: MeshCache,
    editor: Preview,
    failed: bool,
    event: usize,
    bind_error: Option<&'static str>,
}

struct Preview {
    clip: Option<usize>,
    time: f32,
    running: Option<(f64, u64)>,
    looping: bool,
    yaw: f32,
    image: Option<TextureHandle>,
    sampled: Option<(usize, f32, f32)>,
    sheet: sheet::Sheet,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            clip: None,
            time: 0.,
            running: None,
            looping: true,
            yaw: -0.57,
            image: None,
            sampled: None,
            sheet: Default::default(),
        }
    }
}

impl Panel {
    pub(super) fn recording(&self) -> bool {
        self.transforms.pending()
    }

    pub(super) fn event_target(&self) -> Option<EntityId> {
        self.draft.as_ref().map(|d| d.target)
    }

    pub(super) fn draft_label(&self) -> Option<&'static str> {
        if self.transforms.pending() {
            Some("Clip draft")
        } else {
            self.draft.as_ref().map(|_| "Event draft")
        }
    }
    pub(super) fn draw(&mut self, ui: &mut Ui, state: &mut EditorState) {
        if let Some(draft) = &mut self.draft {
            let done = egui::ScrollArea::vertical()
                .id_salt("anim-event")
                .show(ui, |ui| draft.draw(ui, state))
                .inner;
            if done {
                self.draft = None;
            }
            return;
        }
        if self.transforms.draw(ui, state) {
            return;
        }
        let mut bind = false;
        let mut event = None;
        let world = state.world();
        let selection = state.selected().and_then(|id| {
            let key = world.key(id)?;
            Some((id, key, &world.get::<MeshRenderer>(key)?.model))
        });
        let Some((id, key, model)) = selection else {
            self.source = None;
            ui.colored_label(MUTED, "Select an object with an animated model.");
            return;
        };
        let mut reload = false;
        let animator = world.get::<Animator>(key);
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!(
                "#{}   {}",
                id.raw(),
                world.get::<Name>(key).map_or("Model", |n| n.value.as_str())
            ))
            .on_hover_text(model);
            ui.colored_label(MUTED, "Clip preview");
            reload = ui
                .small_button("Reload Model")
                .on_hover_text("Read the model and its external data again")
                .clicked();
            if let (Some(a), Some(s)) = (animator, &mut self.source) {
                if !state.is_playing()
                    && s.id == id
                    && s.model == *model
                    && s.scene.as_deref() == state.current_scene()
                    && s.editor.clip.is_some()
                    && !s.failed
                {
                    let managed = world.get::<xgc_world::AnimationState>(key)
                        .is_some_and(|m| !m.machine.states.is_empty());
                    if managed {
                        ui.colored_label(MUTED, "State machine controls clip");
                    } else if a.blend_duration > 0. {
                        ui.colored_label(GOLD, "Clip transition active");
                    } else {
                        bind = ui.small_button("Bind Clip")
                            .on_hover_text("Assign the preview clip and its duration to this Animator. Reset time to zero.")
                            .clicked();
                        if !a.clip.is_empty() {
                            ui.colored_label(MUTED, format!("Bound   {}", a.clip));
                        }
                    }
                    event = events::buttons(ui, a, &mut s.event);
                }
            }
            if let Some(a) = animator.filter(|_| state.is_playing()) {
                ui.colored_label(GREEN, format!("Game   {}   {:.3} / {:.3} s", a.clip, a.time, a.duration));
            }
        });
        if reload
            || self.source.as_ref().is_none_or(|s| {
                s.id != id || s.model != *model || s.scene.as_deref() != state.current_scene()
            })
        {
            self.source = Some(Box::new(Source {
                id,
                scene: state.current_scene().map(str::to_owned),
                model: model.clone(),
                cache: MeshCache::with_assets(state.asset_paths()),
                editor: Default::default(),
                failed: false,
                event: 0,
                bind_error: None,
            }));
        }
        let s = self.source.as_mut().unwrap();
        // 加载失败后由作者明确重试，避免每帧重复读损坏文件。
        let mesh = if s.failed {
            None
        } else {
            s.cache.get(model).ok().flatten()
        };
        let Some(mesh) = mesh else {
            s.failed = true;
            ui.colored_label(
                GOLD,
                "Cannot read the model. Check its files and use Reload Model.",
            );
            return;
        };
        let Some(set) = mesh.animations.as_ref().filter(|a| !a.clips.is_empty()) else {
            ui.colored_label(MUTED, "This model has no animation clips.");
            return;
        };
        if let (true, Some(i), Some(a)) = (bind, s.editor.clip, animator) {
            let clip = &set.clips[i];
            let changed = clip.name != a.clip || clip.duration != a.duration || a.time != 0.;
            s.bind_error = if changed {
                let model = model.clone();
                bind_clip(state, id, &model, clip).err()
            } else {
                None
            };
            ui.ctx().request_repaint();
            return;
        }
        if let Some(msg) = s.bind_error {
            ui.colored_label(GOLD, msg);
        }
        if let (Some(request), Some(a), Some(i)) = (event, animator, s.editor.clip) {
            s.editor.running = None;
            let clip = &set.clips[i];
            let index = match request {
                events::Request::Add => None,
                events::Request::Edit(idx) => Some(idx),
            };
            let timing = (clip.name.clone(), clip.duration);
            self.draft = Some(Box::new(events::Draft::start(s, key, a, index, timing)));
            ui.ctx().request_repaint();
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("animation-body")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                s.editor.draw(ui, mesh, set, animator);
            });
    }
}

/// 切换预览不写场景。只有明确绑定才重新读盘校验剪辑，再用一个撤销步骤更新三个字段。
fn bind_clip(
    state: &mut EditorState,
    entity: EntityId,
    model: &str,
    clip: &AnimationClip,
) -> Result<(), &'static str> {
    use xgc_world::{Command, Component, Value};
    let mut fresh = MeshCache::with_assets(state.asset_paths());
    if !fresh
        .get(model)
        .ok()
        .flatten()
        .and_then(|m| m.animations.as_ref())
        .and_then(|set| set.clips.iter().find(|c| c.name == clip.name))
        .is_some_and(|c| c.duration == clip.duration)
    {
        return Err("Cannot verify clip. Check the files and use Reload Model.");
    }
    let fields = [
        ("clip", Value::String(clip.name.clone())),
        ("duration", Value::F64(clip.duration.into())),
        ("time", Value::F64(0.)),
    ];
    let plan = state.world().plan(
        fields
            .into_iter()
            .map(|(field, value)| Command::SetField {
                entity,
                component: Animator::ID,
                field: field.into(),
                value,
            })
            .collect(),
    );
    state
        .apply_edit_plan(&plan)
        .map_err(|_| "Cannot bind clip. Check the Animator and retry.")
}

impl Preview {
    fn draw(&mut self, ui: &mut Ui, mesh: &Mesh, set: &AnimationSet, animator: Option<&Animator>) {
        let valid = |i: usize| {
            let c = &set.clips[i];
            !c.name.is_empty()
                && c.duration.is_finite()
                && c.duration > 0.
                && set.clips[..i].iter().all(|other| other.name != c.name)
        };
        if self.clip.is_none() {
            self.clip = (0..set.clips.len())
                .filter(|&i| valid(i))
                .find(|&i| animator.is_some_and(|a| a.clip == set.clips[i].name))
                .or_else(|| (0..set.clips.len()).find(|&i| valid(i)));
        }
        egui::ScrollArea::horizontal()
            .id_salt("animation-clips")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, c) in set.clips.iter().enumerate() {
                        let title = if c.name.is_empty() {
                            "Unnamed"
                        } else {
                            &c.name
                        };
                        let r = ui
                            .push_id(i, |ui| {
                                ui.add_enabled(
                                    valid(i),
                                    egui::Button::new(title).selected(self.clip == Some(i)),
                                )
                            })
                            .inner;
                        if r.on_hover_text(format!("{:.3} s", c.duration))
                            .on_disabled_hover_text("Requires a unique name and positive duration")
                            .clicked()
                        {
                            self.clip = Some(i);
                            self.seek(0.);
                            self.sheet = Default::default();
                        }
                    }
                });
            });
        let Some(index) = self.clip else {
            ui.colored_label(GOLD, "No playable named clip.");
            return;
        };
        let clip = &set.clips[index];
        self.transport(ui, clip);
        let mut body = |ui: &mut Ui| {
            self.pose(ui, mesh, index, clip);
            ui.vertical(|ui| {
                if let Some(t) = self.sheet.draw(ui, set, clip, animator, self.time) {
                    self.seek(t);
                    ui.ctx().request_repaint();
                }
            });
        };
        if ui.available_width() >= 680. {
            ui.horizontal_top(body);
        } else {
            body(ui);
        }
    }

    fn seek(&mut self, t: f32) {
        self.running = None;
        self.time = t;
    }

    fn transport(&mut self, ui: &mut Ui, clip: &AnimationClip) {
        let now = ui.input(|i| i.time);
        let pass = ui.ctx().cumulative_pass_nr();
        let end = clip.duration;
        if let Some((then, n)) = self.running {
            // 切换页签、隐藏或放大其他窗口后不追赶隐藏期间的时间。
            if n + 1 < pass {
                self.running = None;
            } else {
                let t = self.time + (now - then).max(0.) as f32;
                if !self.looping && t >= end {
                    self.seek(end);
                } else {
                    self.time = t.rem_euclid(end);
                    self.running = Some((now, pass));
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Previous Frame").clicked() {
                self.seek((((self.time * FPS - 0.0001).ceil() - 1.) / FPS).max(0.));
            }
            let playing = self.running.is_some();
            let (icon, label) = if playing {
                (Icon::Pause, "Pause Clip")
            } else {
                (Icon::Play, "Play Clip")
            };
            if tool(ui, icon, label, BLUE, playing)
                .on_hover_text("Preview this clip without running scripts")
                .clicked()
            {
                if !playing && self.time >= end {
                    self.time = 0.;
                }
                self.running = (!playing).then_some((now, pass));
            }
            if ui.button("Next Frame").clicked() {
                self.seek((((self.time * FPS + 0.0001).floor() + 1.) / FPS).min(end));
            }
            ui.checkbox(&mut self.looping, "Loop");
            let last = (end * FPS).ceil() as u64;
            let mut frame = if self.time >= end {
                last
            } else {
                (self.time * FPS).round() as u64
            };
            if ui
                .add(
                    egui::DragValue::new(&mut frame)
                        .range(0..=last)
                        .prefix("Frame "),
                )
                .on_hover_text("Drag or enter a frame number on the 60 fps preview grid")
                .changed()
            {
                self.seek((frame as f32 / FPS).min(end));
            }
            ui.add(egui::Label::new(format!("{:.3} / {:.3} s", self.time, end)).extend());
            ui.selectable_value(&mut self.sheet.curves, false, "Dopesheet");
            ui.selectable_value(&mut self.sheet.curves, true, "Curves");
        });
        if self.running.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    fn pose(&mut self, ui: &mut Ui, mesh: &Mesh, index: usize, clip: &AnimationClip) {
        let (rect, res) = ui.allocate_exact_size(vec2(168., 108.), egui::Sense::drag());
        if res.dragged() {
            self.yaw += res.drag_delta().x * 0.014;
        }
        let sample = (index, self.time, self.yaw);
        if self.sampled != Some(sample) {
            self.sampled = Some(sample);
            if let Some(img) = geometry::clip_image(mesh, &clip.name, self.time, self.yaw) {
                if let Some(texture) = &mut self.image {
                    texture.set(img, egui::TextureOptions::LINEAR);
                } else {
                    self.image = Some(ui.ctx().load_texture(
                        "animation-preview",
                        img,
                        egui::TextureOptions::LINEAR,
                    ));
                }
            } else {
                self.image = None;
            }
        }
        if let Some(texture) = &self.image {
            ui.painter().image(
                texture.id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                egui::Color32::WHITE,
            );
            res.on_hover_text("Drag to rotate the sampled pose");
        } else {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Pose unavailable",
                egui::TextStyle::Body.resolve(ui.style()),
                GOLD,
            );
        }
    }
}
