//! 状态图读取当前世界或暂停的播放副本。位置、缩放和选择只属于工作窗口。
use crate::{app::theme::*, EditorState};
use eframe::egui::{self, Ui};
use std::collections::BTreeMap;
use xgc_base::EntityId;
use xgc_world::{
    AnimLayer, AnimationLayers, AnimationState, Animator, Name, StateMachine, TransitionCondition,
    TransitionDef,
};
mod edit;
mod fields;
mod graph;
mod motion;

#[derive(Default)]
pub(super) struct Panel {
    target: Option<(EntityId, Option<String>)>,
    layer: usize,
    page: Page,
    canvas: graph::Canvas,
    motion: motion::Cursor,
    draft: Option<Box<edit::Draft>>,
    error: Option<&'static str>,
}

#[derive(Default, PartialEq, Clone, Copy)]
enum Page {
    #[default]
    Layers,
    Parameters,
    Edges,
}

#[derive(Clone, Copy, PartialEq)]
enum Pick {
    State(usize),
    Edge(usize),
}

struct Layer<'a> {
    machine: Option<&'a StateMachine>,
    current: &'a str,
    parameters: &'a BTreeMap<String, f32>,
    source: &'a str,
    clip: &'a str,
    elapsed: f32,
    duration: f32,
    fallback: f32,
    time: f32,
    state_time: Option<f32>,
    weight: f32,
}

impl<'a> Layer<'a> {
    fn base(a: &'a Animator, s: &'a AnimationState) -> Self {
        Self {
            machine: Some(&s.machine),
            current: if s.state.is_empty() {
                &s.machine.initial
            } else {
                &s.state
            },
            parameters: &s.parameters,
            source: &a.blend_from,
            clip: &a.clip,
            elapsed: a.blend_elapsed,
            duration: a.blend_duration,
            fallback: a.fade_time,
            time: a.time,
            state_time: Some(s.time),
            weight: 1.,
        }
    }

    fn extra(l: &'a AnimLayer) -> Self {
        Self {
            machine: l.machine.as_ref(),
            current: if l.state.is_empty() {
                l.machine.as_ref().map_or("", |m| m.initial.as_str())
            } else {
                &l.state
            },
            parameters: &l.parameters,
            source: &l.fade_from,
            clip: l.effective_clip(),
            elapsed: l.fade_elapsed,
            duration: l.fade_duration,
            fallback: l.fade_time,
            time: l.time,
            state_time: None,
            weight: l.weight.clamp(0., 1.),
        }
    }

    fn fading(&self) -> bool {
        self.duration > 0. && !self.source.is_empty()
    }

    fn alpha(&self) -> f32 {
        if self.fading() {
            (self.elapsed / self.duration).clamp(0., 1.)
        } else {
            1.
        }
    }

    // 运行时只记录淡出片名。多个状态复用片名时不猜来源状态。
    fn previous(&self) -> Option<&str> {
        if !self.fading() {
            return None;
        }
        let mut found = self
            .machine?
            .states
            .iter()
            .filter(|s| s.clip == self.source);
        let first = found.next()?;
        found.next().is_none().then_some(first.name.as_str())
    }

    fn status(&self, ui: &mut Ui, playing: bool) {
        let fields = |ui: &mut Ui| {
            if !self.current.is_empty() {
                ui.colored_label(
                    if playing { GREEN } else { GOLD },
                    format!(
                        "{}   {}",
                        if playing { "Current" } else { "State" },
                        self.current
                    ),
                );
            }
            if playing {
                if let Some(t) = self.state_time {
                    ui.label(format!("State time   {t:.3} s"));
                }
                ui.label(format!("Clip   {}   {:.3} s", self.clip, self.time));
                if self.fading() {
                    let fraction = self.alpha();
                    ui.colored_label(
                        GREEN,
                        format!(
                            "{} {:.0}% → {} {:.0}%",
                            self.source,
                            (1. - fraction) * 100.,
                            self.clip,
                            fraction * 100.
                        ),
                    );
                    ui.colored_label(
                        MUTED,
                        format!("Fade   {:.3} / {:.3} s", self.elapsed, self.duration),
                    );
                }
            }
            ui.colored_label(MUTED, format!("Weight   {:.0}%", self.weight * 100.));
        };
        if ui.available_width() < 520. {
            ui.vertical(fields);
        } else {
            ui.horizontal_wrapped(fields);
        }
    }
}

fn condition(edge: &TransitionDef) -> String {
    match &edge.when {
        None => "Always".into(),
        Some(TransitionCondition::AtLeast { parameter, value }) => {
            format!("{parameter} >= {value}")
        }
        Some(TransitionCondition::Below { parameter, value }) => format!("{parameter} < {value}"),
    }
}
fn ends(edge: &TransitionDef) -> String {
    format!(
        "{} → {}",
        edge.from.as_deref().unwrap_or("Any State"),
        edge.to
    )
}

impl Panel {
    pub(super) fn select_graph(&mut self, state: &EditorState, layer: Option<&str>) {
        let Some(id) = state.selected() else { return };
        if self.draft.is_some() {
            return;
        }
        // 定位只认唯一的同名层。缺层或重名时留在层列表，不猜一个下标。
        let world = state.world();
        let layer = layer
            .and_then(|name| {
                let stack = &world.get::<AnimationLayers>(world.key(id)?)?.layers;
                let mut matching = stack.iter().enumerate().filter(|(_, l)| l.name == name);
                let (index, _) = matching.next()?;
                matching.next().is_none().then_some(index + 1)
            })
            .unwrap_or(0);
        *self = Self {
            target: Some((id, state.current_scene().map(str::to_owned))),
            layer,
            ..Default::default()
        };
    }

    pub(super) fn draft_target(&self) -> Option<(EntityId, u32)> {
        self.draft.as_deref().map(edit::Draft::target)
    }

    pub(super) fn draw(&mut self, ui: &mut Ui, state: &mut EditorState) {
        if let Some(draft) = &mut self.draft {
            if draft.draw(ui, state, &mut self.canvas) {
                self.draft = None;
                self.canvas = Default::default();
                ui.ctx().request_repaint();
            }
            return;
        }
        let world = state.world();
        let Some((id, key, a)) = state.selected().and_then(|id| {
            let key = world.key(id)?;
            Some((id, key, world.get::<Animator>(key)?))
        }) else {
            *self = Self::default();
            ui.colored_label(MUTED, "Select an object with an Animator.");
            return;
        };
        let layers = world
            .get::<AnimationLayers>(key)
            .map_or(&[][..], |l| l.layers.as_slice());
        let target = (id, state.current_scene().map(str::to_owned));
        if self.target.as_ref() != Some(&target) || self.layer > layers.len() {
            *self = Self {
                target: Some(target),
                ..Self::default()
            };
        }
        let empty = AnimationState::default();
        let base = world.get::<AnimationState>(key).unwrap_or(&empty);
        let playing = state.is_playing();
        let character = xgc_sim::owned_by_kcc(world, key);
        if !character {
            self.motion = Default::default();
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!(
                "#{}   {}",
                id.raw(),
                world
                    .get::<Name>(key)
                    .map_or("Animator", |n| n.value.as_str())
            ));
            if playing {
                ui.colored_label(GREEN, format!("Step {}", state.play_log.step));
            }
            if character {
                ui.toggle_value(&mut self.motion.open, "Motion");
            }
            if self.motion.open {
                return;
            }
            if !playing && ui.button("Edit Graph").clicked() {
                match edit::Draft::start(state, id, key, self.layer) {
                    Ok(draft) => {
                        self.error = None;
                        self.draft = Some(Box::new(draft));
                        ui.ctx().request_repaint();
                    }
                    Err(msg) => self.error = Some(msg),
                }
            }
            self.canvas.controls(ui);
        });
        if self.motion.open {
            self.motion.draw(ui, state, id, key);
            return;
        }
        if let Some(msg) = self.error.filter(|_| !playing) {
            ui.colored_label(GOLD, msg);
        }
        let wide = ui.available_width() >= 460.;
        let h = ui.available_height().max(118.);
        ui.horizontal_top(|ui| {
            let side = if wide { 208. } else { 145. };
            ui.allocate_ui_with_layout(
                egui::vec2(side, h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(side);
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.page, Page::Layers, "Layers");
                        ui.selectable_value(&mut self.page, Page::Parameters, "Parameters");
                        ui.selectable_value(&mut self.page, Page::Edges, "Edges");
                    });
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt(("animator-info", self.page as u8, self.layer))
                        .show(ui, |ui| {
                            if self.page == Page::Layers {
                                let old = self.layer;
                                ui.selectable_value(&mut self.layer, 0, "Base Layer");
                                for (i, l) in layers.iter().enumerate() {
                                    ui.push_id(i, |ui| {
                                        ui.horizontal(|ui| {
                                            if ui
                                                .add_sized(
                                                    [side - 50., 22.],
                                                    egui::Button::new(&l.name)
                                                        .selected(self.layer == i + 1)
                                                        .truncate(),
                                                )
                                                .on_hover_text(&l.name)
                                                .clicked()
                                            {
                                                self.layer = i + 1;
                                            }
                                            ui.colored_label(
                                                MUTED,
                                                format!("{:.0}%", l.weight.clamp(0., 1.) * 100.),
                                            );
                                        });
                                    });
                                }
                                if self.layer != old {
                                    self.error = None;
                                    self.canvas = Default::default();
                                }
                                if let Some(l) =
                                    self.layer.checked_sub(1).and_then(|i| layers.get(i))
                                {
                                    ui.colored_label(MUTED, format!("{:?}   Bone mask", l.mode));
                                    if l.mask.is_empty() {
                                        ui.label("All bones");
                                    }
                                    for node in &l.mask {
                                        ui.label(node);
                                    }
                                } else if !a.additive_clip.is_empty() {
                                    ui.colored_label(MUTED, "Additive clip");
                                    ui.label(format!(
                                        "{}   {:.0}%",
                                        a.additive_clip,
                                        a.additive_weight.clamp(0., 1.) * 100.
                                    ));
                                }
                            }
                            let layer = if self.layer == 0 {
                                Layer::base(a, base)
                            } else {
                                Layer::extra(&layers[self.layer - 1])
                            };
                            if self.page == Page::Parameters {
                                if layer.parameters.is_empty() {
                                    ui.colored_label(MUTED, "No parameters");
                                }
                                for (name, value) in layer.parameters {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(name);
                                        ui.colored_label(GREEN, format!("{value:.3}"));
                                    });
                                }
                            }
                            if let Some(m) = layer.machine {
                                if self.page == Page::Edges {
                                    if m.transitions.is_empty() {
                                        ui.colored_label(MUTED, "No transitions");
                                    }
                                    for (i, edge) in m.transitions.iter().enumerate() {
                                        let title = format!("{}   {}", i + 1, ends(edge));
                                        ui.selectable_value(
                                            &mut self.canvas.pick,
                                            Some(Pick::Edge(i)),
                                            title,
                                        );
                                    }
                                }
                                if let Some(pick) = self.canvas.pick {
                                    ui.separator();
                                    details(ui, m, &layer, pick);
                                }
                            }
                        });
                },
            );
            ui.separator();
            ui.vertical(|ui| {
                let layer = if self.layer == 0 {
                    Layer::base(a, base)
                } else {
                    Layer::extra(&layers[self.layer - 1])
                };
                layer.status(ui, playing);
                match layer.machine {
                    Some(m) if !m.states.is_empty() => {
                        if !m.is_usable() {
                            ui.colored_label(GOLD, "Missing entry state");
                        }
                        self.canvas.draw(ui, m, &layer, playing);
                    }
                    _ => {
                        ui.colored_label(MUTED, "No state machine on this layer.");
                    }
                }
            });
        });
    }
}

fn details(ui: &mut Ui, m: &StateMachine, layer: &Layer<'_>, pick: Pick) {
    match pick {
        Pick::State(i) => {
            if let Some(s) = m.states.get(i) {
                ui.strong(&s.name);
                ui.label(format!("Clip   {}", s.clip));
                ui.label(format!(
                    "Speed   {}   {}",
                    s.speed,
                    if s.looping { "Loop" } else { "Once" }
                ));
            }
        }
        Pick::Edge(i) => {
            if let Some(edge) = m.transitions.get(i) {
                ui.strong(ends(edge));
                ui.label(condition(edge));
                if let Some(c) = &edge.when {
                    let name = match c {
                        TransitionCondition::AtLeast { parameter, .. }
                        | TransitionCondition::Below { parameter, .. } => parameter,
                    };
                    if let Some(v) = layer.parameters.get(name) {
                        ui.label(format!("Value   {v:.3}"));
                    } else {
                        ui.colored_label(GOLD, "Missing parameter   0");
                    }
                    let pass = c.matches(layer.parameters);
                    ui.colored_label(
                        if pass { GREEN } else { MUTED },
                        if pass {
                            "Condition met"
                        } else {
                            "Condition unmet"
                        },
                    );
                }
                let duration = if edge.duration > 0. {
                    edge.duration
                } else {
                    layer.fallback
                };
                ui.label(format!("Fade   {duration:.3} s"));
                if m.state_def(&edge.to).is_none()
                    || edge
                        .from
                        .as_deref()
                        .is_some_and(|s| m.state_def(s).is_none())
                {
                    ui.colored_label(GOLD, "Missing state");
                } else if m
                    .transition_for(layer.current, layer.parameters)
                    .is_some_and(|chosen| std::ptr::eq(chosen, edge))
                {
                    ui.colored_label(GREEN, "First match");
                }
            }
        }
    }
}
