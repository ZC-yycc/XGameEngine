//! 场景对象的本地变换关键帧。只创建新的工程剪辑文件，绝不写回导入源或旧剪辑。
use super::{egui, Animator, EditorState, EntityId, Ui, ACTIVE, GOLD, GREEN, MUTED};
use xgc_base::EntityKey;
use xgc_sim::{AnimationClip, RotationKey, ScaleKey, TranslationKey};
use xgc_world::{AnimationState, Command, Component, Transform};

#[derive(Default)]
pub(super) struct Panel {
    draft: Option<Box<Draft>>,
    error: Option<(EntityId, String)>,
}

impl Panel {
    pub(super) fn pending(&self) -> bool {
        self.draft.is_some()
    }

    pub(super) fn draw(&mut self, ui: &mut Ui, state: &mut EditorState) -> bool {
        if let Some(draft) = &mut self.draft {
            if egui::ScrollArea::vertical()
                .id_salt("transform-draft")
                .show(ui, |ui| draft.draw(ui, state))
                .inner
            {
                self.draft = None;
                self.error = None;
            }
            return true;
        }
        let world = state.world();
        let Some(id) = state.selected() else {
            return false;
        };
        let Some(key) = world.key(id) else {
            return false;
        };
        let Some(a) = world.get::<Animator>(key) else {
            return false;
        };
        let bound = !a.transform_clip.is_empty();
        if bound {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("Transform clip   #{}", id.raw()));
                ui.label(&a.transform_clip);
                if state.is_playing() {
                    ui.colored_label(GREEN, format!("Game   {:.3} / {:.3} s", a.time, a.duration));
                }
            });
        }
        if state.is_playing() || state.project.is_none() {
            return bound;
        }
        if !compatible(state, key, a) {
            if bound {
                ui.colored_label(
                    GOLD,
                    "Use a local Transform without a model clip, root motion or state machine.",
                );
            }
            return bound;
        }
        let mut edit = false;
        let mut detach = false;
        ui.horizontal_wrapped(|ui| {
            edit = ui
                .small_button(if bound {
                    "Edit Clip Copy"
                } else {
                    "New Transform Clip"
                })
                .on_hover_text("Record local position, rotation and scale in a new .anim.ron file")
                .clicked();
            if bound {
                detach = ui
                    .small_button("Unbind Clip")
                    .on_hover_text("Clear the file binding and playback time. Keep the asset.")
                    .clicked();
            }
        });
        if edit {
            let current = if bound {
                xgc_host::read_transform_clip(&state.asset_paths(), &a.transform_clip).map(Some)
            } else {
                Ok(None)
            };
            match current {
                Err(err) => self.error = Some((id, err)),
                Ok(source) => {
                    let clip = source
                        .clone()
                        .unwrap_or_else(|| AnimationClip::new("Untitled", 1., vec![]));
                    self.draft = Some(Box::new(Draft {
                        id,
                        key,
                        scene: state.current_scene().map(str::to_owned),
                        original: a.clone(),
                        source,
                        clip,
                        file: String::new(),
                        time: 0.,
                        undo: vec![],
                        redo: vec![],
                        editing: None,
                        channel: 0,
                        error: None,
                    }));
                    ui.ctx().request_repaint();
                    return true;
                }
            }
        }
        if detach {
            let mut next = a.clone();
            next.transform_clip.clear();
            next.time = 0.;
            next.duration = 0.;
            let plan = plan(state, id, &next, &["transform_clip", "time", "duration"]);
            self.error = state
                .apply_edit_plan(&plan)
                .err()
                .map(|_| (id, "Cannot clear the binding.".into()));
            return true;
        }
        if let Some((target, error)) = &self.error {
            if *target == id {
                ui.colored_label(GOLD, error);
            }
        }
        bound
    }
}

fn compatible(state: &EditorState, key: EntityKey, a: &Animator) -> bool {
    let world = state.world();
    world.has::<Transform>(key)
        && !world.has::<AnimationState>(key)
        && a.clip.is_empty()
        && a.root_motion.is_empty()
        && a.blend_duration <= 0.
}

fn plan(state: &EditorState, entity: EntityId, a: &Animator, fields: &[&str]) -> xgc_world::Plan {
    state.world().plan(
        fields
            .iter()
            .map(|field| Command::SetField {
                entity,
                component: Animator::ID,
                field: (*field).into(),
                value: a.get_field(field).expect("内建动画字段"),
            })
            .collect(),
    )
}

struct Draft {
    id: EntityId,
    key: EntityKey,
    scene: Option<String>,
    original: Animator,
    source: Option<AnimationClip>,
    file: String,
    clip: AnimationClip,
    undo: Vec<AnimationClip>,
    redo: Vec<AnimationClip>,
    time: f32,
    channel: usize,
    editing: Option<Transform>,
    error: Option<&'static str>,
}

impl Draft {
    fn check(&self, state: &EditorState) -> Result<(), &'static str> {
        if state.is_playing() {
            return Err("Stop Play to edit the clip.");
        }
        let world = state.world();
        if state.current_scene() != self.scene.as_deref()
            || world.key(self.id) != Some(self.key)
            || world.get::<Animator>(self.key) != Some(&self.original)
            || !compatible(state, self.key, &self.original)
        {
            return Err("Target changed. Check the original Animator or cancel.");
        }
        Ok(())
    }

    fn save(&mut self, state: &mut EditorState) -> Result<(), &'static str> {
        self.check(state)?;
        if state.selected() != Some(self.id) {
            return Err("Select the original object.");
        }
        if self.editing.is_some() {
            return Err("Apply or discard key edits first.");
        }
        let file = self.file.trim();
        let name = file.strip_suffix(".anim.ron").unwrap_or(file);
        if name.is_empty() {
            return Err("Enter a clip name.");
        }
        let project = state.project.as_ref().ok_or("Open a project first.")?;
        if let Some(source) = &self.source {
            if xgc_host::read_transform_clip(&state.asset_paths(), &self.original.transform_clip)
                .as_ref()
                .ok()
                != Some(source)
            {
                return Err("Source changed. Restore the original clip before creating this copy.");
            }
        }
        self.clip.name = name.to_owned();
        self.clip
            .validate_transform()
            .map_err(|_| "Check key times, duration and rotation.")?;
        let data = self
            .clip
            .to_ron()
            .map_err(|_| "Cannot encode transform clip.")?;
        if xgc_sim::load_clip_ron(&data).as_ref() != Ok(&self.clip) {
            return Err("Cannot verify transform keys.");
        }
        // 录制值是局部绝对姿态。中性基准与引用、时长和游标一次入栈。
        let mut next = self.original.clone();
        next.transform_clip = format!("{name}.anim.ron");
        next.time = 0.;
        next.duration = self.clip.duration;
        next.base_position = [0.; 3];
        next.base_rotation = [0., 0., 0., 1.];
        next.base_scale = [1.; 3];
        let change = plan(
            state,
            self.id,
            &next,
            &[
                "transform_clip",
                "time",
                "duration",
                "base_position",
                "base_rotation",
                "base_scale",
            ],
        );
        if !change.is_valid() {
            return Err("Cannot bind the clip to this Animator.");
        }
        project.create_transform_clip(&next.transform_clip,data.as_bytes()).map_err(|err|{
            if err.is_project_conflict() {"Project changed. Reopen it before creating assets."}
            else if matches!(err,xgc_store::StoreError::Io(ref io) if io.kind()==std::io::ErrorKind::AlreadyExists) {
                "File already exists. Choose another name."
            } else {"Cannot create clip. Check the name and write access."}
        })?;
        state
            .apply_edit_plan(&change)
            .map_err(|_| "File created but binding failed. Use the saved file in Inspector.")
    }

    fn update(&mut self, pose: Option<Transform>) {
        let t = self.time;
        let mut next = self.clip.clone();
        next.translation.retain(|k| k.time != t);
        next.rotation.retain(|k| k.time != t);
        next.scale.retain(|k| k.time != t);
        if let Some(p) = pose {
            next.translation.push(TranslationKey {
                time: t,
                value: p.position,
            });
            next.rotation.push(RotationKey {
                time: t,
                value: p.rotation,
            });
            next.scale.push(ScaleKey {
                time: t,
                value: p.scale,
            });
            next.translation.sort_by(|a, b| a.time.total_cmp(&b.time));
            next.rotation.sort_by(|a, b| a.time.total_cmp(&b.time));
            next.scale.sort_by(|a, b| a.time.total_cmp(&b.time));
        }
        if next != self.clip {
            self.redo.clear();
            self.undo.push(std::mem::replace(&mut self.clip, next));
            if self.undo.len() > 64 {
                self.undo.remove(0);
            }
        }
        self.error = None;
    }

    fn keys(&self) -> Vec<f32> {
        let mut keys: Vec<_> = self
            .clip
            .translation
            .iter()
            .map(|k| k.time)
            .chain(self.clip.rotation.iter().map(|k| k.time))
            .chain(self.clip.scale.iter().map(|k| k.time))
            .collect();
        keys.sort_by(f32::total_cmp);
        keys.dedup();
        keys
    }

    fn sample(&self, t: f32) -> Transform {
        Transform {
            position: self.clip.sample_translation(t),
            rotation: self.clip.sample_rotation(t),
            scale: self.clip.sample_scale(t),
        }
    }

    fn draw(&mut self, ui: &mut Ui, state: &mut EditorState) -> bool {
        let check = self.check(state);
        let selected = state.selected() == Some(self.id);
        let editable = selected && check.is_ok();
        let mut cancel = false;
        let mut create = false;
        let keys = self.keys();
        ui.horizontal_wrapped(|ui|{
            ui.strong(format!("Local transform   #{}",self.id.raw()));
            if !selected&&check.is_ok()&&ui.button("Return to Object").clicked(){state.select(Some(self.id));}
            ui.add(egui::TextEdit::singleline(&mut self.file).desired_width(143.).hint_text("Clip name"));
            ui.colored_label(MUTED,".anim.ron");
            create=ui.add_enabled(editable&&self.editing.is_none()&&!keys.is_empty()&&!self.file.trim().is_empty(),
                egui::Button::new("Create and Bind").fill(ACTIVE)).on_hover_text("Create a new file in the project root. Undo restores the binding and keeps the file.").clicked();
            cancel=ui.button("Cancel Clip").clicked();
        });
        if let Err(hint) = check {
            ui.colored_label(GOLD, hint);
        } else if !selected {
            ui.colored_label(
                GOLD,
                "Selection changed. Return to the original object to record.",
            );
        }
        if let Some(msg) = self.error {
            ui.colored_label(GOLD, msg);
        }
        if create {
            match self.save(state) {
                Ok(()) => return true,
                Err(err) => self.error = Some(err),
            }
        }
        if cancel {
            return true;
        }

        ui.add_enabled_ui(editable&&self.editing.is_none(),|ui|{
            ui.horizontal_wrapped(|ui|{
                ui.label("Length");
                ui.add(egui::DragValue::new(&mut self.clip.duration).range(0.001..=86400.).clamp_existing_to_range(false).speed(0.01).suffix(" s"));
                if ui.small_button("Start").clicked(){self.time=0.;}
                if ui.small_button("End").clicked(){self.time=self.clip.duration;}
                ui.label("Time");
                ui.add(egui::DragValue::new(&mut self.time).range(0. ..=self.clip.duration).speed(0.01).fixed_decimals(4).suffix(" s"));
                if ui.button(if keys.contains(&self.time){"Replace Key"}else{"Record Key"}).on_hover_text("Capture the selected object's local position, quaternion and scale at this time").clicked(){
                    if let Some(p)=state.world().get::<Transform>(self.key){self.update(Some(*p));}
                }
                if ui.button("Edit Values").clicked(){
                    self.editing=if keys.is_empty(){state.world().get::<Transform>(self.key).copied()}else{Some(self.sample(self.time))};
                }
                if ui.add_enabled(keys.contains(&self.time),egui::Button::new("Delete Key")).clicked(){self.update(None);}
                if ui.add_enabled(!self.undo.is_empty(),egui::Button::new("Undo Key")).clicked(){
                    self.redo.push(std::mem::replace(&mut self.clip,self.undo.pop().unwrap()));
                }
                if ui.add_enabled(!self.redo.is_empty(),egui::Button::new("Redo Key")).clicked(){
                    self.undo.push(std::mem::replace(&mut self.clip,self.redo.pop().unwrap()));
                }
            });
        });
        if self.editing.is_some() {
            ui.add_enabled_ui(editable, |ui| self.edit_pose(ui));
        }
        let keys = self.keys();
        if keys.is_empty() {
            ui.colored_label(MUTED,"Move the object in Scene and record its local transform, or enter values directly.");
        } else {
            if keys.last().is_some_and(|t| *t > self.clip.duration) {
                ui.colored_label(
                    GOLD,
                    "Keys exceed the clip length. Extend the clip or remove the late keys.",
                );
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(if keys.len() == 1 {
                    "1 key".into()
                } else {
                    format!("{} keys", keys.len())
                });
                for (index, label) in ["Position", "Rotation", "Scale"].iter().enumerate() {
                    ui.selectable_value(&mut self.channel, index, *label);
                }
                let pose = self.sample(self.time);
                for (i, v) in components(&pose, self.channel).iter().enumerate() {
                    ui.colored_label(colors()[i], format!("{} {:.3}", ["X", "Y", "Z", "W"][i], v));
                }
            });
            ui.add_enabled_ui(self.editing.is_none(), |ui| self.graph(ui, &keys));
        }
        false
    }

    fn edit_pose(&mut self, ui: &mut Ui) {
        let pose = self.editing.as_mut().unwrap();
        egui::Grid::new("local-pose")
            .num_columns(5)
            .spacing(egui::vec2(5., 3.))
            .show(ui, |ui| {
                for (name, values) in [
                    ("Position", pose.position.as_mut_slice()),
                    ("Rotation XYZW", pose.rotation.as_mut_slice()),
                    ("Scale", pose.scale.as_mut_slice()),
                ] {
                    ui.label(name);
                    for (i, value) in values.iter_mut().enumerate() {
                        ui.add_sized(
                            [60., 22.],
                            egui::DragValue::new(value).speed(0.01).max_decimals(4),
                        )
                        .on_hover_text(format!(
                            "{} {}",
                            name,
                            ["X", "Y", "Z", "W"][i]
                        ));
                    }
                    ui.end_row();
                }
            });
        ui.horizontal_wrapped(|ui| {
            let mut p = self.editing.unwrap();
            let norm = p.rotation.iter().map(|x| x * x).sum::<f32>().sqrt();
            let valid = norm.is_finite()
                && norm > 1e-6
                && p.position.iter().chain(&p.scale).all(|x| x.is_finite());
            if ui
                .add_enabled(valid, egui::Button::new("Apply Key"))
                .clicked()
            {
                p.rotation = p.rotation.map(|x| x / norm);
                self.update(Some(p));
                self.editing = None;
            }
            if ui.button("Discard Values").clicked() {
                self.editing = None;
            }
            if !valid {
                ui.colored_label(GOLD, "Enter finite values and a nonzero rotation.");
            }
        });
    }

    fn graph(&mut self, ui: &mut Ui, keys: &[f32]) {
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(1.), 120.),
            egui::Sense::click_and_drag(),
        );
        if rect.width() < 24. {
            return;
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 2., ui.visuals().extreme_bg_color);
        let mut plot = rect.shrink2(egui::vec2(7., 14.));
        plot.max.y -= 12.;
        let x = |t: f32| plot.left() + plot.width() * (t / self.clip.duration);
        if let Some(point) = response.interact_pointer_pos() {
            let t = keys
                .iter()
                .copied()
                .filter(|&k| k <= self.clip.duration)
                .min_by(|&a, &b| (x(a) - point.x).abs().total_cmp(&(x(b) - point.x).abs()));
            self.time = t
                .filter(|&v| (x(v) - point.x).abs() < 5.)
                .unwrap_or_else(|| {
                    self.clip.duration * ((point.x - plot.left()) / plot.width()).clamp(0., 1.)
                });
        }
        let poses: Vec<_> = (0..=160)
            .map(|i| self.sample(self.clip.duration * (i as f32 / 160.)))
            .collect();
        let (min, max) = poses
            .iter()
            .flat_map(|p| components(p, self.channel))
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
                (lo.min(v), hi.max(v))
            });
        let span = (max as f64 - min as f64).max(0.01);
        let y = |v: f32| {
            plot.center().y
                - plot.height() * ((v as f64 - (max as f64 + min as f64) * 0.5) / span) as f32
        };
        let divisions = if plot.width() < 360. {
            2
        } else if plot.width() < 680. {
            4
        } else {
            8
        };
        for i in 0..=divisions {
            let t = self.clip.duration * (i as f32 / divisions as f32);
            let align = if i == 0 {
                egui::Align2::LEFT_BOTTOM
            } else if i == divisions {
                egui::Align2::RIGHT_BOTTOM
            } else {
                egui::Align2::CENTER_BOTTOM
            };
            painter.text(
                egui::pos2(x(t), rect.bottom() - 2.),
                align,
                format!("{t:.3}"),
                egui::FontId::proportional(11.),
                MUTED,
            );
            painter.vline(
                x(t),
                rect.y_range(),
                ui.visuals().widgets.noninteractive.bg_stroke,
            );
        }
        for (i, &color) in colors()
            .iter()
            .enumerate()
            .take(components(&poses[0], self.channel).len())
        {
            let pts = poses
                .iter()
                .enumerate()
                .map(|(n, p)| {
                    egui::pos2(
                        x(self.clip.duration * (n as f32 / 160.)),
                        y(components(p, self.channel)[i]),
                    )
                })
                .collect();
            painter.add(egui::Shape::line(pts, egui::Stroke::new(1.5, color)));
        }
        for &t in keys {
            if t <= self.clip.duration {
                painter.circle_filled(
                    egui::pos2(x(t), rect.top() + 7.),
                    3.5,
                    if self.time == t { GOLD } else { MUTED },
                );
            }
        }
        painter.vline(x(self.time), rect.y_range(), egui::Stroke::new(1.5, GOLD));
    }
}

fn colors() -> [egui::Color32; 4] {
    [egui::Color32::LIGHT_RED, GREEN, super::BLUE, MUTED]
}

fn components(pose: &Transform, index: usize) -> &[f32] {
    match index {
        0 => &pose.position,
        1 => &pose.rotation,
        _ => &pose.scale,
    }
}
