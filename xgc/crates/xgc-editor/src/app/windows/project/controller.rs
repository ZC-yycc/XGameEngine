//! 工程输入诊断只轮询自己的设备，不给 Game 发送事件，也不套用玩家的个人覆盖。
use super::field;
use crate::app::theme::*;
use eframe::egui::{self, vec2, Stroke, Ui};
use std::time::Duration;
use xgc_host::window::WindowInput;
use xgc_sim::{Binding, InputMap, InputState, PadAxis, PadState};
use xgc_store::ProjectSession;

pub(in crate::app::windows) struct ControllerMonitor {
    input: WindowInput,
    map: Result<Option<InputMap>, String>,
    paused: bool,
}

pub(super) fn show(
    ui: &mut Ui,
    project: &ProjectSession,
    monitor: &mut Option<Box<ControllerMonitor>>,
) {
    let Some(active) = monitor else {
        if ui
            .button("Controller Monitor")
            .on_hover_text("Check live controller input against saved project bindings")
            .clicked()
        {
            *monitor = Some(Box::new(ControllerMonitor {
                input: WindowInput::default(),
                map: xgc_host::project_input_map(project),
                paused: false,
            }));
        }
        return;
    };
    let mut close = false;
    ui.horizontal_wrapped(|ui| {
        close = ui.button("Stop Monitor").clicked();
        if ui
            .button("Reload Map")
            .on_hover_text("Read the saved bindings again")
            .clicked()
        {
            active.map = xgc_host::project_input_map(project);
        }
    });
    if close {
        *monitor = None;
        return;
    }
    let focused = ui.input(|i| i.focused);
    let pad = if focused {
        active.input.controller_sample()
    } else {
        None
    };
    if focused && cfg!(windows) {
        ui.ctx().request_repaint_after(if pad.is_some() {
            Duration::from_millis(33)
        } else {
            Duration::from_secs(1)
        });
    }
    if !cfg!(windows) {
        ui.colored_label(MUTED, "Controller sampling requires XInput on Windows.");
    } else if !focused {
        ui.colored_label(MUTED, "Focus the editor to resume sampling.");
    } else if pad.is_none() {
        ui.colored_label(GOLD, "No XInput controller detected");
        ui.label(
            "Connect a controller to check buttons, sticks and triggers. Detection is automatic.",
        );
    }
    let state = InputState {
        pad,
        ..Default::default()
    };
    if let Some(pad) = &state.pad {
        device(ui, pad);
    }
    match &active.map {
        Ok(Some(map)) => bindings(ui, map, &state, &mut active.paused),
        Ok(None) => {
            ui.colored_label(MUTED, "No input map assigned.");
        }
        Err(_) => {
            ui.colored_label(
                GOLD,
                "Cannot read the input map. Check its path and contents, then reload.",
            );
        }
    }
}

fn device(ui: &mut Ui, pad: &PadState) {
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(GREEN, "XInput connected");
        if pad.buttons().is_empty() {
            ui.colored_label(MUTED, "No buttons held");
        }
        for b in pad.buttons() {
            ui.label(format!("{b:?}"));
        }
    });
    ui.horizontal_wrapped(|ui| {
        stick(ui, pad, PadAxis::LeftX, PadAxis::LeftY, "Left stick");
        stick(ui, pad, PadAxis::RightX, PadAxis::RightY, "Right stick");
    });
    egui::Grid::new("pad-axes")
        .striped(true)
        .min_col_width(38.)
        .spacing([10., 3.])
        .show(ui, |ui| {
            for title in ["Axis", "Raw", "Dead zone", "Output"] {
                ui.colored_label(MUTED, title);
            }
            ui.end_row();
            for &axis in PadAxis::ALL {
                ui.label(format!("{axis:?}"));
                ui.monospace(pad.raw_axis(axis).to_string());
                ui.monospace(axis.dead_zone().to_string());
                let v = pad.axis(axis);
                ui.colored_label(if v == 0. { MUTED } else { GREEN }, format!("{v:+.3}"));
                ui.end_row();
            }
        });
}

fn stick(ui: &mut Ui, pad: &PadState, x: PadAxis, y: PadAxis, title: &str) {
    let (rect, response) = ui.allocate_exact_size(vec2(110., 118.), egui::Sense::hover());
    let p = ui.painter();
    let center = rect.center() - vec2(0., 9.);
    let r = 46.;
    p.circle(center, r, FIELD, Stroke::new(1., BORDER));
    p.circle(
        center,
        r * f32::from(x.dead_zone()) / 32767.,
        BAR,
        Stroke::new(1., MUTED),
    );
    let raw = vec2(f32::from(pad.raw_axis(x)), -f32::from(pad.raw_axis(y))) / 32767.;
    let value = vec2(pad.axis(x), -pad.axis(y));
    p.line_segment([center, center + value * r], Stroke::new(2., BLUE));
    p.circle_filled(center + value * r, 3.5, BLUE);
    p.circle_stroke(center + raw * r, 5., Stroke::new(1.4, GOLD));
    p.text(
        rect.center_bottom(),
        egui::Align2::CENTER_BOTTOM,
        title,
        egui::TextStyle::Body.resolve(ui.style()),
        INK,
    );
    response.on_hover_text("The gold ring shows the raw position. The blue dot shows the output after the circular dead zone.");
}

fn has_pad(items: &[Binding]) -> bool {
    items
        .iter()
        .any(|b| matches!(b, Binding::Analog(_) | Binding::Pad(_)))
}

fn bindings(ui: &mut Ui, map: &InputMap, state: &InputState, paused: &mut bool) {
    ui.separator();
    if !map.actions.values().any(|items| has_pad(items))
        && !map
            .axes
            .values()
            .any(|a| has_pad(&a.negative) || has_pad(&a.positive))
    {
        ui.colored_label(MUTED, "No controller bindings in this map.");
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.strong("Project bindings");
        ui.selectable_value(paused, false, "Gameplay");
        ui.selectable_value(paused, true, "Paused Menu");
    });
    let mut any = false;
    for (name, items) in &map.actions {
        if map.context(name).active(*paused) && has_pad(items) {
            any = true;
            let value = if state.pad.is_none() {
                "Unavailable"
            } else if map.action_down(name, state) {
                "Down"
            } else {
                "Up"
            };
            field(ui, name, value);
        }
    }
    for (name, axis) in &map.axes {
        if map.context(name).active(*paused) && (has_pad(&axis.positive) || has_pad(&axis.negative))
        {
            any = true;
            let value = if state.pad.is_some() {
                format!("{:+.3}", map.axis_value(name, state))
            } else {
                "Unavailable".to_owned()
            };
            field(ui, name, value);
        }
    }
    if !any {
        ui.colored_label(MUTED, "No controller bindings active in this mode.");
    }
}

#[test]
fn controller_monitor_displays_measured_values_and_clears_them_on_disconnect() {
    let map = InputMap::parse_ron(
        r#"(
        actions: {"Select":[Pad(South)]},
        axes: {"Walk":(positive:[Analog(LeftX)])},
        contexts: {"Walk": Gameplay, "Select": PausedMenu}
    )"#,
    )
    .unwrap();
    let mut pad = PadState::default();
    pad.set_axis(PadAxis::LeftX, 20000).unwrap();
    pad.set_axis(PadAxis::RightY, 8689).unwrap();
    pad.set_axis(PadAxis::LeftTrigger, 31).unwrap();
    pad.set_button(xgc_sim::PadButton::South, true);
    let ctx = egui::Context::default();
    let render = |pad: Option<PadState>, mut paused| {
        let state = InputState {
            pad,
            ..Default::default()
        };
        let out = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                if let Some(pad) = &state.pad {
                    device(ui, pad);
                }
                bindings(ui, &map, &state, &mut paused);
            });
        });
        out.shapes
            .into_iter()
            .filter_map(|item| match item.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let rows = render(Some(pad.clone()), false);
    for value in ["20000", "7849", "8689", "30", "+0.004", "Walk"] {
        assert!(rows.iter().any(|s| s == value), "{value} {rows:?}");
    }
    let v = format!("{:+.3}", pad.axis(PadAxis::LeftX));
    assert_eq!(rows.iter().filter(|s| **s == v).count(), 2);
    assert!(!rows.iter().any(|s| s == "Select"));
    let rows = render(Some(pad), true);
    assert!(rows.iter().any(|s| s == "Down"));
    assert!(!rows.iter().any(|s| s == "Walk"));
    let rows = render(None, true);
    assert!(rows.iter().any(|s| s == "Unavailable"));
    assert!(!rows.iter().any(|s| s == "Down" || s == "20000"));
}
