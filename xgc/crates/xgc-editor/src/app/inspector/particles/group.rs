//! 同一组参数既可单选也可多选。只从配置读取当前值，不把扩展参数伪装成反射路径。
use super::super::{gesture, mixed, EditorApp};
use super::{
    egui, inactive, setting, shape_defaults, shape_name, visible, EmissionShape, ParticleBlend,
    ParticleConfig, ParticleEmitter, Ui, DEFAULT_EXTENTS, SETTINGS,
};
use crate::app::theme::*;
use xgc_base::EntityId;
use xgc_world::{Command, Component, Value};

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Scalar(f32),
    Axis([f32; 3]),
    Rgba([f32; 4]),
    Blend(ParticleBlend),
    Shape(&'static str),
    Flag(bool),
}

impl Part {
    fn read(c: &ParticleConfig, key: &str) -> Option<Self> {
        if inactive(key, c).is_some() {
            return None;
        }
        Some(match key {
            "end_color" => Self::Rgba(c.end_color),
            "start_size" => Self::Scalar(c.start_size),
            "end_size" => Self::Scalar(c.end_size),
            "blend" => Self::Blend(c.blend),
            "shape" => Self::Shape(shape_name(c.shape)),
            "radius" => {
                let EmissionShape::Sphere { radius } = c.shape else {
                    return None;
                };
                Self::Scalar(radius)
            }
            "half_extents" => {
                let EmissionShape::Box { half_extents } = c.shape else {
                    return None;
                };
                Self::Axis(half_extents)
            }
            "direction" => Self::Axis(c.direction),
            "spread" => Self::Scalar(c.spread),
            "drag" => Self::Scalar(c.drag),
            "duration" => Self::Scalar(c.duration),
            "looping" => Self::Flag(c.looping),
            _ => return None,
        })
    }

    fn default_for(key: &str) -> Self {
        match key {
            "half_extents" => Self::Axis(DEFAULT_EXTENTS),
            "looping" => Self::Flag(ParticleConfig::default().looping),
            _ => Self::read(&ParticleConfig::default(), key).expect("已登记的发射器参数"),
        }
    }

    fn label(self) -> String {
        match self {
            Self::Scalar(v) => v.to_string(),
            Self::Axis([x, y, z]) => format!("[{x}, {y}, {z}]"),
            Self::Rgba([r, g, b, a]) => format!("[{r}, {g}, {b}, {a}]"),
            Self::Shape(s) => s.into(),
            Self::Blend(ParticleBlend::Alpha) => "Alpha".into(),
            Self::Blend(ParticleBlend::Additive) => "Additive".into(),
            Self::Flag(v) => if v { "On" } else { "Off" }.into(),
        }
    }

    fn apply(
        self,
        key: &str,
        anchor: Option<Self>,
        c: &mut ParticleConfig,
    ) -> Result<(), &'static str> {
        if let Some(why) = inactive(key, c) {
            return Err(why);
        }
        let axes = |next: [f32; 3], current: [f32; 3]| match anchor {
            Some(Self::Axis(old)) => std::array::from_fn(|i| {
                if old[i] != next[i] {
                    next[i]
                } else {
                    current[i]
                }
            }),
            _ => next,
        };
        match (key, self) {
            ("end_color", Self::Rgba(next)) => match anchor {
                Some(Self::Rgba(old)) if old[..3] == next[..3] => c.end_color[3] = next[3],
                Some(_) => c.end_color[..3].copy_from_slice(&next[..3]),
                None => c.end_color = next,
            },
            ("start_size", Self::Scalar(v)) => c.start_size = v,
            ("end_size", Self::Scalar(v)) => c.end_size = v,
            ("blend", Self::Blend(v)) => c.blend = v,
            ("shape", Self::Shape(name)) => {
                // 仅切换类型。已经是目标形状的对象保留自己的尺寸。
                if shape_name(c.shape) != name {
                    c.shape = shape_defaults(name);
                }
            }
            ("radius", Self::Scalar(radius)) => c.shape = EmissionShape::Sphere { radius },
            ("half_extents", Self::Axis(v)) => {
                let EmissionShape::Box { half_extents } = &mut c.shape else {
                    return Err("Choose Box first.");
                };
                *half_extents = axes(v, *half_extents);
            }
            ("direction", Self::Axis(v)) => {
                c.direction = axes(v, c.direction);
                if !super::direction_valid(c) {
                    return Err("Direction must be nonzero.");
                }
            }
            ("spread", Self::Scalar(v)) => c.spread = v,
            ("drag", Self::Scalar(v)) => c.drag = v,
            ("duration", Self::Scalar(v)) => c.duration = v,
            ("looping", Self::Flag(v)) => c.looping = v,
            _ => return Err("Choose a valid particle setting."),
        }
        Ok(())
    }
}

pub(in crate::app::inspector) struct Edit {
    key: &'static str,
    label: &'static str,
    value: Part,
    anchor: Option<Part>,
}

impl Edit {
    pub(in crate::app::inspector) fn commit(
        self,
        ui: &Ui,
        app: &mut EditorApp<'_>,
    ) -> Result<String, String> {
        let pending = app.windows.particle_draft.as_ref().map(|d| d.entity);
        let state = &mut app.state;
        let ids = state.group();
        if ids.is_empty() || state.inspector_pin().is_some() || state.is_playing() {
            return Err("Select the emitters again.".into());
        }
        let world = state.world();
        let mut commands = Vec::new();
        for &id in ids {
            if pending == Some(id) {
                return Err(format!("Finish the raw draft on #{id} first."));
            }
            let e = world
                .key(id)
                .and_then(|k| world.get::<ParticleEmitter>(k))
                .ok_or_else(|| format!("Missing emitter on #{id}"))?;
            let mut c = ParticleConfig::parse_for_edit(&e.config)
                .map_err(|_| format!("Invalid configuration on #{id}"))?;
            let old = Part::read(&c, self.key);
            self.value
                .apply(self.key, self.anchor, &mut c)
                .map_err(|why| format!("#{id}  {why}"))?;
            if old == Part::read(&c, self.key) {
                continue;
            }
            if c != c.clone().sanitized() {
                return Err(format!("Check {} on #{id}.", self.label));
            }
            commands.push(Command::SetField {
                entity: id,
                component: ParticleEmitter::ID,
                field: "config".into(),
                value: Value::String(ParticleEmitter::config_ron(&c)),
            });
        }
        if commands.is_empty() {
            return Ok("Values unchanged".into());
        }
        let count = commands.len();
        let total = ids.len();
        let plan = world.plan(commands);
        gesture::apply(ui, state, &plan)
            .map_err(|_| "Cannot update all emitters. Check the selection.")?;
        Ok(format!(
            "{} changed on {count} of {total} objects",
            self.label
        ))
    }
}

fn draft(app: &EditorApp<'_>, id: EntityId) -> bool {
    app.windows
        .particle_draft
        .as_ref()
        .is_some_and(|d| d.entity == id)
}

pub(in crate::app::inspector) enum Request {
    Set(Edit),
    Inspect(EntityId),
}

pub(in crate::app::inspector) fn draw(
    ui: &mut Ui,
    app: &EditorApp<'_>,
    query: &str,
) -> Option<Request> {
    let ids = app.state.group();
    let world = app.state.world();
    let relevant = |key: &str, label: &str, title: &str| {
        query == "config" || visible(key, label, title, query)
    };
    if !SETTINGS.iter().any(|&(k, l, g)| relevant(k, l, g)) {
        return None;
    }
    let rows: Vec<_> = ids
        .iter()
        .map(|&id| {
            world
                .key(id)
                .and_then(|k| world.get::<ParticleEmitter>(k))
                .and_then(|e| ParticleConfig::parse_for_edit(&e.config).ok())
        })
        .collect();
    let invalid = rows.iter().any(Option::is_none);
    let blocked = ids.iter().enumerate().find_map(|(i, &id)| {
        if draft(app, id) {
            Some((id, "Finish the raw draft"))
        } else if rows[i].is_none() {
            Some((id, "Invalid configuration"))
        } else {
            None
        }
    });
    let mut request = None;
    for &(key, label, title) in SETTINGS {
        if !relevant(key, label, title) {
            continue;
        }
        let get = |i: usize| rows[i].as_ref().and_then(|c| Part::read(c, key));
        let first = get(0);
        let mixed = (1..ids.len()).any(|i| get(i) != first);
        if !mixed && first.is_none() && blocked.is_none() && (query.is_empty() || query == "config")
        {
            continue;
        }
        let value = if invalid {
            "Check source".into()
        } else if mixed {
            "Mixed".into()
        } else {
            first.map_or_else(|| "Inactive".into(), Part::label)
        };
        ui.push_id(("emitter-config", key), |ui| {
            if !mixed::header(ui, label, &format!("config  {key}"), &value, mixed, || {
                value.clone()
            }) {
                return;
            }
            let inactive_row = rows
                .iter()
                .enumerate()
                .find_map(|(i, c)| inactive(key, c.as_ref()?).map(|why| (ids[i], why)));
            let writable = blocked.is_none() && inactive_row.is_none();
            let set = |value, anchor| {
                Request::Set(Edit {
                    key,
                    label,
                    value,
                    anchor,
                })
            };
            egui::Frame::none()
                .fill(BAR)
                .inner_margin(6.)
                .rounding(3.)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if let Some((id, msg)) = blocked {
                        ui.colored_label(GOLD, format!("{msg} on #{id}"));
                        if ui.button(format!("Inspect #{id}")).clicked() {
                            request = Some(Request::Inspect(id));
                        }
                    } else if let Some((id, reason)) = inactive_row {
                        ui.colored_label(GOLD, format!("Inactive on #{id}"));
                        ui.colored_label(MUTED, reason);
                    } else if let Some(mut next) = rows[0].clone() {
                        let reset = Part::default_for(key);
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(MUTED, format!("Edit from #{}", ids[0]));
                            if ui
                                .button("Reset Field")
                                .on_hover_text(format!("Default for all   {}", reset.label()))
                                .clicked()
                            {
                                request = Some(set(reset, None));
                            }
                        });
                        if ui.horizontal(|ui| setting(ui, key, &mut next)).inner {
                            if let Some(p) = Part::read(&next, key) {
                                request = Some(set(p, first));
                            }
                        }
                    }
                    if let Some(i) = mixed::compare_rows(ui, ids, mixed && writable, |ui, i| {
                        let summary = get(i).map_or_else(
                            || {
                                if rows[i].is_none() {
                                    "Invalid"
                                } else {
                                    "Inactive"
                                }
                                .into()
                            },
                            Part::label,
                        );
                        ui.add(egui::Label::new(&summary).truncate())
                            .on_hover_text(summary);
                    }) {
                        if let Some(part) = get(i) {
                            request = Some(set(part, None));
                        }
                    }
                });
        });
    }
    request
}
