//! 数值编辑仍走属性栏的字段命令。换算只用于显示，浏览异常值不会改写作者数据。
use super::{egui, value_editor, Component, ComponentRow, FieldSchema, Value, GOLD, MUTED};
use xgc_sim::{audio_pitch, PITCH_RANGE};
use xgc_world::{audio_volume, AudioGain, AudioSource, Transform};

pub(super) fn label(id: u32, path: &str) -> Option<&'static str> {
    if id == AudioGain::ID.0 && path == "gain" {
        return Some("Runtime gain");
    }
    if id != AudioSource::ID.0 {
        return None;
    }
    Some(match path {
        "clip" => "Audio clip",
        "volume" => "Volume",
        "pitch" => "Pitch & speed",
        "looping" => "Loop",
        "autoplay" => "Play on start",
        "spatial" => "Spatial audio",
        "bus" => "Bus",
        _ => return None,
    })
}

pub(super) fn prepare(component: &mut ComponentRow) {
    if component.id != AudioSource::ID.0 {
        return;
    }
    for field in &mut component.fields {
        let schema = &mut field.schema;
        let (min, max) = match schema.name.as_str() {
            "volume" => (0., 1.),
            "pitch" => (*PITCH_RANGE.start() as f64, *PITCH_RANGE.end() as f64),
            _ => continue,
        };
        schema.min = Some(min);
        schema.max = Some(max);
        schema.step = Some(0.01);
    }
}

pub(super) fn gain_status(state: &crate::EditorState, ids: &[u32]) -> Option<&'static str> {
    if !ids.contains(&AudioSource::ID.0) {
        Some("Missing audio source")
    } else if !ids.contains(&Transform::ID.0) {
        Some("Missing local transform")
    } else if !state.is_playing() {
        Some("Not running")
    } else if state
        .play
        .as_ref()
        .is_some_and(|session| !session.scene_stepped)
    {
        Some("Waiting for first frame")
    } else {
        None
    }
}

fn level(v: f32) -> String {
    if v == 0. {
        "Muted".into()
    } else if !v.is_finite() || v < 0. {
        "Invalid gain".into()
    } else {
        format!("{:.1} dB", 20. * v.log10())
    }
}

pub(super) fn draw(
    ui: &mut egui::Ui,
    schema: &FieldSchema,
    value: &Value,
    editable: bool,
    gain_status: Option<&str>,
) -> Option<Value> {
    match (schema.name.as_str(), value) {
        ("gain", Value::F64(v)) => {
            if let Some(status) = gain_status {
                ui.colored_label(MUTED, status);
            } else {
                ui.label(format!("{v:.2}"));
                ui.colored_label(MUTED, level(*v as f32));
            }
            None
        }
        ("volume" | "pitch", Value::F64(current)) => {
            let size = egui::vec2(
                (ui.available_width() - 80.).clamp(44., 68.),
                ui.available_height(),
            );
            let edited = ui
                .allocate_ui(size, |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
                    ui.spacing_mut().interact_size.x = size.x;
                    if editable {
                        value_editor(ui, value, schema)
                    } else {
                        ui.label(format!("{current:.2}"));
                        None
                    }
                })
                .inner;
            let raw = edited
                .as_ref()
                .and_then(Value::as_f32)
                .unwrap_or(*current as f32);
            let volume = schema.name == "volume";
            let effective = if volume {
                audio_volume(raw)
            } else {
                audio_pitch(raw)
            };
            let hint = if volume {
                "Linear volume from 0 to 1. A value of 1 is 0 dB."
            } else {
                "1× is normal speed. Speed also affects pitch."
            };
            let (text, color) = if effective != raw {
                (format!("Effective {effective:.2}"), GOLD)
            } else if volume {
                (level(effective), MUTED)
            } else {
                (
                    format!("{}–{}×", PITCH_RANGE.start(), PITCH_RANGE.end()),
                    MUTED,
                )
            };
            ui.add(egui::Label::new(egui::RichText::new(text).color(color)).truncate())
                .on_hover_text(hint);
            edited
        }
        ("bus", Value::String(current)) => super::values::choice(
            ui,
            current,
            editable,
            AudioSource::BUS_NAMES.into_iter().map(|bus| (bus, bus)),
        ),
        (_, Value::Bool(current)) => {
            let mut next = *current;
            ui.add_enabled_ui(editable, |ui| {
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                    ui.checkbox(&mut next, "")
                        .on_hover_text(if *current { "On" } else { "Off" });
                });
            });
            (editable && next != *current).then_some(Value::Bool(next))
        }
        _ => None,
    }
}
