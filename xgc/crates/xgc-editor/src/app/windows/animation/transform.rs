//! 场景对象的本地变换关键帧。只创建新的工程剪辑文件，绝不写回导入源或旧剪辑。
use super::{egui, Animator, EditorState, EntityId, Ui, ACTIVE, GOLD, GREEN, MUTED};
use crate::app::clip_graph::{colors, components, graph, key_times, sample};
use crate::resource_ops::clips::{commands, compatible};
use xgc_base::EntityKey;
use xgc_sim::{AnimationClip, RotationKey, ScaleKey, TranslationKey};
use xgc_world::Transform;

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
            self.error = commands(state, id, None)
                .and_then(|changes| state.apply_edit_plan(&state.world().plan(changes)))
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
        let file = format!("{name}.anim.ron");
        let changes = commands(state, self.id, Some((&file, self.clip.duration)))
            .map_err(|_| "Cannot bind the clip to this Animator.")?;
        let change = state.world().plan(changes);
        if !change.is_valid() {
            return Err("Cannot bind the clip to this Animator.");
        }
        project.create_transform_clip(&file,data.as_bytes()).map_err(|err|{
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

    fn draw(&mut self, ui: &mut Ui, state: &mut EditorState) -> bool {
        let check = self.check(state);
        let selected = state.selected() == Some(self.id);
        let editable = selected && check.is_ok();
        let mut cancel = false;
        let mut create = false;
        let keys = key_times(&self.clip);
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
                    self.editing=if keys.is_empty(){state.world().get::<Transform>(self.key).copied()}else{Some(sample(&self.clip,self.time))};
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
        let keys = key_times(&self.clip);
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
                let pose = sample(&self.clip, self.time);
                for (i, v) in components(&pose, self.channel).iter().enumerate() {
                    ui.colored_label(colors()[i], format!("{} {:.3}", ["X", "Y", "Z", "W"][i], v));
                }
            });
            ui.add_enabled_ui(self.editing.is_none(), |ui| {
                graph(ui, &self.clip, &keys, self.channel, &mut self.time)
            });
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
}
