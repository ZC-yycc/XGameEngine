//! 统一编辑器层级、命令按钮与矢量符号。所有尺寸均为 egui 逻辑点。
use eframe::egui::{self, pos2, vec2, Color32 as Color, Rect, Stroke, Ui};
use xgc_reflect::Value;
pub const BASE: Color = Color::from_rgb(21, 23, 26);
pub const PANEL: Color = Color::from_rgb(34, 37, 42);
pub const BAR: Color = Color::from_rgb(43, 47, 53);
pub const FIELD: Color = Color::from_rgb(23, 25, 29);
pub const BORDER: Color = Color::from_rgb(60, 65, 73);
pub const INK: Color = Color::from_rgb(224, 228, 235);
pub const MUTED: Color = Color::from_rgb(155, 165, 178);
pub const BLUE: Color = Color::from_rgb(61, 157, 255);
pub const ACTIVE: Color = Color::from_rgb(25, 93, 161);
pub const GREEN: Color = Color::from_rgb(102, 213, 137);
pub const GOLD: Color = Color::from_rgb(244, 183, 86);
pub const AXES: [Color; 4] = [
    Color::from_rgb(245, 89, 90),
    Color::from_rgb(106, 203, 108),
    Color::from_rgb(72, 153, 255),
    MUTED,
];

pub fn install(ctx: &egui::Context) {
    ctx.style_mut(|s| {
        s.visuals = egui::Visuals::dark();
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.extreme_bg_color = FIELD;
        v.faint_bg_color = BAR;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.selection.bg_fill = ACTIVE;
        v.selection.stroke = Stroke::new(1.0, Color::WHITE);
        v.widgets.noninteractive.fg_stroke.color = INK;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.inactive.bg_fill = FIELD;
        v.widgets.inactive.weak_bg_fill = Color::from_rgb(52, 56, 63);
        v.widgets.inactive.fg_stroke.color = INK;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
        for w in [
            &mut v.widgets.active,
            &mut v.widgets.hovered,
            &mut v.widgets.open,
        ] {
            w.weak_bg_fill = Color::from_rgb(65, 75, 88);
            w.bg_fill = BAR;
            w.bg_stroke = Stroke::new(1.0, BLUE);
            w.fg_stroke.color = Color::WHITE;
            w.expansion = 0.0;
        }
        s.spacing.item_spacing = vec2(5.0, 4.0);
        s.spacing.button_padding = vec2(7.0, 3.0);
        s.spacing.interact_size = vec2(32.0, 22.0);
        s.spacing.indent = 13.0;
        s.spacing.scroll.bar_width = 6.0;
        for t in [egui::TextStyle::Body, egui::TextStyle::Button] {
            s.text_styles.insert(t, egui::FontId::proportional(13.0));
        }
    });
}

#[derive(Clone, Copy)]
pub enum Icon {
    Eye,
    Light,
    Pointer,
    Cube,
    Camera,
    Pin,
    Layers,
    Folder,
    Save,
    New,
    Delete,
    Undo,
    Redo,
    Play,
    Pause,
    Step,
    Stop,
    Move,
    Rotate,
    Scale,
    Snap,
    Focus,
    Full,
    Search,
    Details,
    Code,
    Sound,
    Image,
    Material,
    File,
    Refresh,
    Edit,
    Warning,
    Close,
}
pub fn glyph(p: &egui::Painter, rect: Rect, icon: Icon, color: Color) {
    let at = |x: f32, y: f32| rect.min + vec2(x, y) * (rect.width() / 16.0);
    let stroke = Stroke::new((rect.width() / 12.0).clamp(1.35, 2.2), color);
    let line = |pts: &[(f32, f32)]| {
        p.add(egui::Shape::line(
            pts.iter().map(|&(x, y)| at(x, y)).collect(),
            stroke,
        ));
    };
    let block = |x, y, u, v| {
        p.rect_filled(Rect::from_two_pos(at(x, y), at(u, v)), 0.7, color);
    };
    let tri = |x, y, z| {
        p.add(egui::Shape::convex_polygon(
            vec![x, y, z],
            color,
            Stroke::NONE,
        ));
    };
    use Icon::*;
    match icon {
        Light => {
            p.circle_stroke(at(8., 8.), rect.width() * 0.23, stroke);
            for i in 0..8 {
                let (y, x) = (std::f32::consts::TAU * i as f32 / 8.).sin_cos();
                line(&[(8. + 5.6 * x, 8. + 5.6 * y), (8. + 7.5 * x, 8. + 7.5 * y)]);
            }
        }
        Eye => {
            line(&[
                (1., 8.),
                (4., 4.5),
                (8., 3.),
                (12., 4.5),
                (15., 8.),
                (12., 11.5),
                (8., 13.),
                (4., 11.5),
                (1., 8.),
            ]);
            p.circle_filled(at(8., 8.), rect.width() * 0.145, color);
        }
        Pointer => {
            line(&[
                (2., 1.),
                (14., 8.),
                (9., 9.),
                (12., 14.),
                (10., 15.),
                (7., 10.),
                (4., 13.),
                (2., 1.),
            ]);
        }
        Cube => {
            line(&[
                (8., 1.),
                (14., 4.5),
                (14., 11.5),
                (8., 15.),
                (2., 11.5),
                (2., 4.5),
                (8., 1.),
            ]);
            line(&[(2., 4.5), (8., 8.), (14., 4.5)]);
            line(&[(8., 8.), (8., 15.)]);
        }
        Layers => {
            line(&[(8., 1.), (15., 5.), (8., 9.), (1., 5.), (8., 1.)]);
            for y in [8., 11.] {
                line(&[(1., y), (8., y + 4.), (15., y)]);
            }
        }
        Pin => {
            line(&[
                (7., 2.),
                (14., 9.),
                (12., 9.),
                (9., 12.),
                (9., 14.),
                (2., 7.),
                (4., 7.),
                (7., 4.),
                (7., 2.),
            ]);
            line(&[(5.5, 10.5), (1., 15.)]);
        }
        Camera => {
            block(1., 4., 10., 12.);
            tri(at(9., 8.), at(15., 3.), at(15., 13.));
        }
        Folder => {
            block(1., 3., 7., 6.);
            block(1., 5., 15., 13.);
        }
        Save => {
            line(&[
                (2., 2.),
                (11., 2.),
                (14., 5.),
                (14., 14.),
                (2., 14.),
                (2., 2.),
            ]);
            line(&[(5., 2.), (5., 6.), (10., 6.), (10., 2.)]);
            line(&[(5., 14.), (5., 9.), (11., 9.), (11., 14.)]);
        }
        New => {
            block(7., 2., 9., 14.);
            block(2., 7., 14., 9.);
        }
        Delete => {
            line(&[(3., 5.), (4., 14.), (12., 14.), (13., 5.)]);
            block(1., 3., 15., 4.5);
            block(6., 1., 10., 3.);
        }
        Undo | Redo => {
            let x = |v: f32| if matches!(icon, Redo) { 16. - v } else { v };
            tri(at(x(1.), 6.), at(x(7.), 1.), at(x(7.), 11.));
            line(&[
                (x(6.), 6.),
                (x(10.), 6.),
                (x(13.), 8.),
                (x(14.), 10.),
                (x(14.), 14.),
            ]);
        }
        Play | Step => {
            tri(at(3., 1.5), at(13., 8.), at(3., 14.5));
            if matches!(icon, Step) {
                block(13., 2., 15., 14.);
            }
        }
        Pause => {
            block(3., 2., 6.5, 14.);
            block(9.5, 2., 13., 14.);
        }
        Stop => block(2., 2., 14., 14.),
        Move => {
            line(&[(1., 8.), (15., 8.)]);
            line(&[(8., 1.), (8., 15.)]);
            for (a, b) in [(1., 4.), (15., 12.)] {
                line(&[(b, 5.), (a, 8.), (b, 11.)]);
                line(&[(5., b), (8., a), (11., b)]);
            }
        }
        Rotate | Refresh => {
            line(&[
                (14., 7.),
                (13., 4.),
                (10., 2.),
                (6., 2.),
                (3., 4.),
                (2., 8.),
                (3., 12.),
                (6., 14.),
                (10., 14.),
                (13., 12.),
            ]);
            tri(at(15., 9.), at(15., 3.), at(9., 8.));
        }
        Scale => {
            line(&[(6., 3.), (2., 3.), (2., 14.), (13., 14.), (13., 10.)]);
            line(&[(6., 10.), (14., 2.)]);
            line(&[(8., 2.), (14., 2.), (14., 8.)]);
        }
        Snap => {
            for a in [4.5, 11.5] {
                line(&[(a, 1.), (a, 15.)]);
                line(&[(1., a), (15., a)]);
            }
        }
        Focus | Full => {
            for (a, b) in [(2., 6.), (14., 10.)] {
                for (c, d) in [(2., 6.), (14., 10.)] {
                    line(&[(a, d), (a, c), (b, c)]);
                }
            }
            if matches!(icon, Focus) {
                p.circle_stroke(at(8., 8.), rect.width() * 0.17, stroke);
            }
        }
        Search => {
            p.circle_stroke(at(6.5, 6.5), rect.width() * 0.29, stroke);
            line(&[(10., 10.), (15., 15.)]);
        }
        Details => {
            for (y, x) in [(3., 6.), (8., 11.), (13., 4.)] {
                line(&[(1., y), (15., y)]);
                block(x - 1.5, y - 2., x + 1.5, y + 2.);
            }
        }
        Code => {
            line(&[(5., 4.), (1., 8.), (5., 12.)]);
            line(&[(11., 4.), (15., 8.), (11., 12.)]);
            line(&[(9., 2.), (7., 14.)]);
        }
        Material => {
            p.circle_stroke(rect.center(), rect.width() * 0.42, stroke);
            line(&[(4., 6.), (5., 4.5), (7., 3.7)]);
            line(&[(4., 11.), (7., 12.), (10., 11.), (12., 9.), (13., 6.)]);
        }
        Image | File => {
            p.rect_stroke(rect.shrink(1.5), 1.0, stroke);
            if matches!(icon, File) {
                for y in [5., 8., 11.] {
                    line(&[(4., y), (11., y)]);
                }
            }
            if matches!(icon, Image) {
                line(&[(2., 12.), (6., 7.), (9., 10.), (11., 8.), (14., 12.)]);
                p.circle_filled(at(11., 5.), rect.width() * 0.08, color);
            }
        }
        Sound => {
            for (x, h) in [(2., 2.), (5., 5.), (8., 7.), (11., 4.), (14., 2.)] {
                line(&[(x, 8. - h), (x, 8. + h)]);
            }
        }
        Edit => {
            line(&[
                (2., 14.),
                (3., 10.),
                (11.5, 1.5),
                (14.5, 4.5),
                (6., 13.),
                (2., 14.),
            ]);
            line(&[(9.5, 3.5), (12.5, 6.5)]);
        }
        Warning => {
            line(&[(8., 1.5), (15., 14.), (1., 14.), (8., 1.5)]);
            line(&[(8., 6.), (8., 9.)]);
            p.circle_filled(at(8., 11.5), rect.width() / 16., color);
        }
        Close => {
            line(&[(3., 3.), (13., 13.)]);
            line(&[(3., 13.), (13., 3.)]);
        }
    }
}

pub fn icon(ui: &mut Ui, symbol: Icon, color: Color) {
    let (r, _) = ui.allocate_exact_size(vec2(16., 16.), egui::Sense::hover());
    glyph(ui.painter(), r, symbol, color);
}

fn tool_layout(ui: &Ui, label: &str) -> (f32, std::sync::Arc<egui::Galley>) {
    let font = egui::FontId::proportional(13.);
    let text = ui.painter().layout_no_wrap(label.into(), font, INK);
    let w = if label.is_empty() {
        28.
    } else {
        37. + text.size().x
    };
    (w, text)
}

pub fn tool_width(ui: &Ui, label: &str) -> f32 {
    tool_layout(ui, label).0
}

pub fn tool(ui: &mut Ui, symbol: Icon, label: &str, color: Color, active: bool) -> egui::Response {
    let (w, text) = tool_layout(ui, label);
    let (r, res) = ui.allocate_exact_size(vec2(w, 27.), egui::Sense::click());
    let p = ui.painter();
    if active || res.hovered() || res.has_focus() {
        p.rect_filled(r, 3., if active { ACTIVE } else { BORDER });
    }
    let center = pos2(r.left() + 14., r.center().y);
    glyph(
        p,
        Rect::from_center_size(center, vec2(16., 16.)),
        symbol,
        if active { Color::WHITE } else { color },
    );
    if !label.is_empty() {
        p.galley(
            pos2(r.left() + 28., center.y - text.size().y / 2.),
            text,
            INK,
        );
    }
    res.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// 留出右侧计数区。搜索栏绘制完才能知道本帧的命中数，不能落后一帧。
pub fn heading_with(
    ui: &mut Ui,
    symbol: Icon,
    title: impl FnOnce(&mut Ui),
    actions: impl FnOnce(&mut Ui),
) -> Rect {
    let area = ui
        .horizontal(|ui| {
            ui.set_height(27.);
            icon(ui, symbol, BLUE);
            title(ui);
            actions(ui);
            ui.available_rect_before_wrap()
        })
        .inner;
    ui.separator();
    area
}

pub fn heading_count(ui: &Ui, area: Rect, count: String) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let text = ui.painter().layout_no_wrap(count, font, MUTED);
    let size = text.size();
    ui.painter()
        .with_clip_rect(ui.clip_rect().intersect(area))
        .galley(
            area.right_center() - vec2(size.x, size.y * 0.5),
            text,
            MUTED,
        );
}

pub fn search(ui: &mut Ui, query: &mut String, hint: &str) -> egui::Response {
    egui::Frame::none()
        .fill(FIELD)
        .rounding(4.)
        .inner_margin(egui::Margin::symmetric(6., 1.))
        .stroke(Stroke::new(1., BORDER))
        .show(ui, |ui| {
            // 空输入也为清除按钮保留底色，首个字符出现时外框宽度不变。
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                icon(ui, Icon::Search, MUTED);
                // egui 为长文本额外分配光标滚动空间。让它只影响输入框内部，
                // 避免长查询推走清除按钮、相邻工具和整个视口。
                let width = (ui.available_width() - 22.).max(26.);
                let (_, rect) = ui.allocate_space(vec2(width, 22.));
                let mut field = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                field.shrink_clip_rect(rect);
                let mut edit = field.add(
                    egui::TextEdit::singleline(query)
                        .frame(false)
                        .margin(egui::Margin::symmetric(1., 1.))
                        .hint_text(hint)
                        .desired_width(f32::INFINITY),
                );
                ui.spacing_mut().button_padding.x = 2.;
                if !query.is_empty() && ui.small_button("×").clicked() {
                    query.clear();
                    edit.mark_changed();
                }
                edit
            })
            .inner
        })
        .inner
}

/// 写回预览和属性详情使用相同的字段表示。
pub(super) fn describe(value: &Value) -> String {
    let numbers = |v: &[f64]| {
        format!(
            "[{}]",
            v.iter().map(f64::to_string).collect::<Vec<_>>().join(", ")
        )
    };
    match value {
        Value::String(s) if s.is_empty() => "\"\"".into(),
        Value::String(s) => s.clone(),
        Value::Bool(v) => v.to_string(),
        Value::F64(v) => v.to_string(),
        Value::I64(v) => v.to_string(),
        Value::Entity(v) => format!("#{v}"),
        Value::Vec2(v) => numbers(v),
        Value::Vec3(v) => numbers(v),
        Value::Vec4(v) | Value::Quat(v) => numbers(v),
        Value::List(items) => format!(
            "[{}]",
            items.iter().map(describe).collect::<Vec<_>>().join(", ")
        ),
        Value::Struct(map) | Value::Map(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(key, v)| format!("{key}: {}", describe(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Enum { variant, payload } => format!("{variant}({})", describe(payload)),
    }
}

pub fn warning(ui: &mut Ui, error: &str) {
    ui.add(egui::Label::new(egui::RichText::new(error).color(AXES[0])).truncate())
        .on_hover_text(error);
}
