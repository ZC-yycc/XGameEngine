//! 状态图草稿与世界分离。基础层按组件比对，附加层写回整个列表，因此必须核对整份层栈。
use super::{
    egui, fields, graph::Canvas, AnimationLayers, AnimationState, Animator, EditorState, EntityId,
    Layer, Ui, ACTIVE, GOLD, MUTED,
};
use xgc_base::EntityKey;
use xgc_world::{Command, Component, ComponentData, MeshRenderer};

enum Source {
    Base(Option<AnimationState>),
    Extra(usize, AnimationLayers),
}

pub(super) struct Draft {
    id: EntityId,
    key: EntityKey,
    scene: Option<String>,
    model: String,
    original: Source,
    data: AnimationState,
    clips: Vec<String>,
    form: fields::Form,
    error: Option<&'static str>,
}

const MODEL_ERROR: &str = "Cannot verify model clips. Check the files and retry.";

fn clips(state: &EditorState, model: &str) -> Result<Vec<String>, &'static str> {
    let mut cache = xgc_render::MeshCache::with_assets(state.asset_paths());
    let set = cache
        .get(model)
        .ok()
        .flatten()
        .and_then(|m| m.animations.as_ref())
        .filter(|set| !set.clips.is_empty())
        .ok_or(MODEL_ERROR)?;
    Ok(set.clips.iter().map(|c| c.name.clone()).collect())
}

impl Draft {
    pub(super) fn target(&self) -> (EntityId, u32) {
        let component = match &self.original {
            Source::Base(_) => AnimationState::ID,
            Source::Extra(..) => AnimationLayers::ID,
        };
        (self.id, component.0)
    }

    pub(super) fn start(
        state: &EditorState,
        id: EntityId,
        key: EntityKey,
        layer: usize,
    ) -> Result<Self, &'static str> {
        let world = state.world();
        let model = world
            .get::<MeshRenderer>(key)
            .ok_or("Assign an animated model first.")?
            .model
            .clone();
        let (original, data) = if let Some(i) = layer.checked_sub(1) {
            let stack = world.get::<AnimationLayers>(key).ok_or("Select a layer.")?;
            let l = stack.layers.get(i).ok_or("Select a layer.")?;
            (
                Source::Extra(i, stack.clone()),
                AnimationState {
                    machine: l.machine.clone().unwrap_or_default(),
                    parameters: l.parameters.clone(),
                    ..Default::default()
                },
            )
        } else {
            let s = world.get::<AnimationState>(key);
            (Source::Base(s.cloned()), s.cloned().unwrap_or_default())
        };
        let draft = Self {
            id,
            key,
            scene: state.current_scene().map(str::to_owned),
            clips: clips(state, &model)?,
            model,
            original,
            data,
            form: Default::default(),
            error: None,
        };
        draft.check(state)?;
        Ok(draft)
    }

    fn check(&self, state: &EditorState) -> Result<EntityKey, &'static str> {
        if state.is_playing() {
            return Err("Stop Play to edit this graph.");
        }
        if self.scene.as_deref() != state.current_scene() {
            return Err("Return to the original scene.");
        }
        let world = state.world();
        let key = world
            .key(self.id)
            .ok_or("Object missing. Restore it or cancel.")?;
        let animator = world
            .get::<Animator>(key)
            .ok_or("Restore the Animator or cancel.")?;
        if !animator.transform_clip.is_empty() {
            return Err("Remove the transform clip before editing a model graph.");
        }
        if world
            .get::<MeshRenderer>(key)
            .is_none_or(|m| m.model != self.model)
        {
            return Err("Restore the original model or cancel.");
        }
        let same = match &self.original {
            Source::Base(s) => world.get::<AnimationState>(key) == s.as_ref(),
            Source::Extra(_, stack) => world.get::<AnimationLayers>(key) == Some(stack),
        };
        if !same {
            return Err("Graph changed. Restore the original or cancel.");
        }
        Ok(key)
    }

    fn changed(&self) -> bool {
        let data = &self.data;
        match &self.original {
            Source::Base(s) => s.as_ref() != Some(data),
            Source::Extra(i, stack) => {
                let l = &stack.layers[*i];
                l.machine.as_ref() != Some(&data.machine) || l.parameters != data.parameters
            }
        }
    }

    fn apply(&self, state: &mut EditorState) -> Result<(), &'static str> {
        let entity = self.id;
        if self.check(state)? != self.key || state.selected() != Some(entity) {
            return Err("Select the original object and reconnect this draft.");
        }
        fields::validate(&self.data, &clips(state, &self.model)?)?;
        let commands = match &self.original {
            Source::Base(saved) => {
                let mut data = self.data.clone();
                data.state.clear();
                data.time = 0.;
                let component = ComponentData::from_component(&data);
                if let Some(previous) = saved {
                    component
                        .fields
                        .into_iter()
                        .filter(|(k, v)| previous.get_field(k).as_ref() != Some(v))
                        .map(|(field, value)| Command::SetField {
                            entity,
                            component: AnimationState::ID,
                            field,
                            value,
                        })
                        .collect()
                } else {
                    vec![Command::AddComponent { entity, component }]
                }
            }
            Source::Extra(i, stack) => {
                let mut stack = stack.clone();
                let layer = &mut stack.layers[*i];
                layer.machine = Some(self.data.machine.clone());
                layer.parameters.clone_from(&self.data.parameters);
                layer.state.clear();
                layer.time = 0.;
                layer.fade_from.clear();
                layer.fade_elapsed = 0.;
                layer.fade_duration = 0.;
                vec![Command::SetField {
                    entity,
                    component: AnimationLayers::ID,
                    field: "layers".into(),
                    value: stack.layers_value(),
                }]
            }
        };
        let plan = state.world().plan(commands);
        state
            .apply_edit_plan(&plan)
            .map_err(|_| "Graph was not applied. Check the component and retry.")
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        state: &mut EditorState,
        canvas: &mut Canvas,
    ) -> bool {
        let target = self.check(state);
        let selected = state.selected() == Some(self.id);
        let valid = self
            .form
            .pending(&self.data.machine)
            .map_or_else(|| fields::validate(&self.data, &self.clips), Err);
        let ready = selected && target == Ok(self.key);
        let mut cancel = false;
        let mut apply = false;
        let mut wrap_controls = false;
        ui.horizontal_wrapped(|ui| {
            let name = match &self.original {
                Source::Base(_) => "Base Layer",
                Source::Extra(i, s) => &s.layers[*i].name,
            };
            ui.strong(format!("#{}   {name}", self.id.raw()));
            apply = ui
                .add_enabled(
                    ready && valid.is_ok() && self.changed(),
                    egui::Button::new("Apply Graph").fill(ACTIVE),
                )
                .on_hover_text(
                    "Commit this layer and restart its state at entry. Save the scene to keep it.",
                )
                .clicked();
            cancel = ui.button("Cancel Graph").clicked();
            if let Ok(key) = target {
                if !selected {
                    if ui.button("Return to Object").clicked() {
                        state.select(Some(self.id));
                    }
                } else if key != self.key && ui.button("Reconnect Draft").clicked() {
                    self.key = key;
                }
            }
            wrap_controls = ui.max_rect().right() - ui.next_widget_position().x < 235.;
            if !wrap_controls {
                canvas.controls(ui);
            }
        });
        if wrap_controls {
            ui.horizontal_wrapped(|ui| canvas.controls(ui));
        }
        if cancel {
            return true;
        }
        if apply {
            match self.apply(state) {
                Ok(()) => return true,
                Err(msg) => self.error = Some(msg),
            }
        }
        if let Some(msg) = target.err().or(valid.err()).or(self.error) {
            ui.colored_label(GOLD, msg);
        } else if !ready {
            ui.colored_label(GOLD, "Check the original object before applying.");
        }
        let height = ui.available_height().max(95.);
        let side = (ui.available_width() * 0.48).clamp(176., 300.);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(side, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(side);
                    egui::ScrollArea::vertical()
                        .id_salt("graph-form")
                        .show(ui, |ui| {
                            self.form
                                .draw(ui, &mut self.data, &self.clips, &mut canvas.pick);
                        });
                },
            );
            ui.separator();
            ui.vertical(|ui| {
                if self.data.machine.states.is_empty() {
                    ui.colored_label(MUTED, "Add a state to start this graph.");
                } else {
                    let animator = Animator::default();
                    let layer = Layer::base(&animator, &self.data);
                    let before = canvas.pick;
                    canvas.draw(ui, &self.data.machine, &layer, false);
                    if canvas.pick != before {
                        self.form.show_parameters = false;
                    }
                }
            });
        });
        false
    }
}
