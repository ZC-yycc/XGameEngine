//! 选择器与录制面板共用关键帧时刻、插值和局部绝对姿态曲线。
use super::theme::{BLUE, GOLD, GREEN, MUTED};
use eframe::egui::{self, Ui};
use xgc_sim::AnimationClip;
use xgc_world::Transform;

pub(super) fn key_times(clip: &AnimationClip) -> Vec<f32> {
    let mut keys: Vec<_> = clip
        .translation
        .iter()
        .map(|k| k.time)
        .chain(clip.rotation.iter().map(|k| k.time))
        .chain(clip.scale.iter().map(|k| k.time))
        .collect();
    keys.sort_by(f32::total_cmp);
    keys.dedup();
    keys
}

pub(super) fn sample(clip: &AnimationClip, t: f32) -> Transform {
    Transform {
        position: clip.sample_translation(t),
        rotation: clip.sample_rotation(t),
        scale: clip.sample_scale(t),
    }
}

pub(super) fn graph(
    ui: &mut Ui,
    clip: &AnimationClip,
    keys: &[f32],
    channel: usize,
    time: &mut f32,
) {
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
    let x = |t: f32| plot.left() + plot.width() * (t / clip.duration);
    if let Some(point) = crate::app::clicks::plot_position(&response) {
        let t = keys
            .iter()
            .copied()
            .filter(|&k| k <= clip.duration)
            .min_by(|&a, &b| (x(a) - point.x).abs().total_cmp(&(x(b) - point.x).abs()));
        *time = t
            .filter(|&v| (x(v) - point.x).abs() < 5.)
            .unwrap_or_else(|| {
                clip.duration * ((point.x - plot.left()) / plot.width()).clamp(0., 1.)
            });
    }
    let poses: Vec<_> = (0..=160)
        .map(|i| sample(clip, clip.duration * (i as f32 / 160.)))
        .collect();
    let (min, max) = poses
        .iter()
        .flat_map(|p| components(p, channel))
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
        let t = clip.duration * (i as f32 / divisions as f32);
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
        .take(components(&poses[0], channel).len())
    {
        let pts = poses
            .iter()
            .enumerate()
            .map(|(n, p)| {
                egui::pos2(
                    x(clip.duration * (n as f32 / 160.)),
                    y(components(p, channel)[i]),
                )
            })
            .collect();
        painter.add(egui::Shape::line(pts, egui::Stroke::new(1.5, color)));
    }
    for &t in keys {
        if t <= clip.duration {
            painter.circle_filled(
                egui::pos2(x(t), rect.top() + 7.),
                3.5,
                if *time == t { GOLD } else { MUTED },
            );
        }
    }
    painter.vline(x(*time), rect.y_range(), egui::Stroke::new(1.5, GOLD));
}

pub(super) fn colors() -> [egui::Color32; 4] {
    [egui::Color32::LIGHT_RED, GREEN, BLUE, MUTED]
}

pub(super) fn components(pose: &Transform, index: usize) -> &[f32] {
    match index {
        0 => &pose.position,
        1 => &pose.rotation,
        _ => &pose.scale,
    }
}
