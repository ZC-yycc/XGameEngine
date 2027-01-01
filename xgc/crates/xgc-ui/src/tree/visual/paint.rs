use super::{Face, Frame, Look, Op, WidgetId, WidgetTree};
use crate::{
    draw::{Color, Rect},
    input::MenuLayout,
    layout::{Geometry, Hit, Part},
    Button, Choice, Label, NumberBox, TableRow, TextBox, Toggle, TreeRow,
};

enum Direction {
    Right,
    Up,
    Down,
}
impl Frame<'_> {
    fn rounded(&mut self, r: Rect, radius: f32, color: Color) {
        let [x, y] = r.min;
        let [u, v] = r.max;
        let a = radius.min((u - x) * 0.5).min((v - y) * 0.5);
        if a <= 0. {
            return;
        }
        self.push(Op::Box(
            Rect {
                min: [x, y + a],
                max: [u, v - a],
            },
            color,
        ));
        for y in [y + a, v - a] {
            self.push(Op::Stroke([x + a, y], [u - a, y], 2. * a, color));
        }
    }

    fn arrow(&mut self, [x, y]: [f32; 2], direction: Direction, color: Color) {
        let d = self.scale * 3.5;
        let point = |a: f32, b: f32| match direction {
            Direction::Right => [x + b * d, y + a * d],
            Direction::Up => [x + a * d, y - b * d],
            Direction::Down => [x + a * d, y + b * d],
        };
        for a in [-1., 1.] {
            self.push(Op::Stroke(
                point(a, -0.45),
                point(0., 0.55),
                1.5 * self.scale,
                color,
            ));
        }
    }

    fn rim(&mut self, r: Rect, width: f32, color: Color) {
        let [x, y] = r.min;
        let [u, v] = r.max;
        for (a, b) in [
            ([x, y], [u, y + width]),
            ([x, v - width], [u, v]),
            ([x, y], [x + width, v]),
            ([u - width, y], [u, v]),
        ] {
            self.push(Op::Box(Rect { min: a, max: b }, color));
        }
    }

    pub(super) fn control(
        &mut self,
        t: &WidgetTree,
        id: WidgetId,
        g: &Geometry,
        look: Look<'_>,
    ) -> Result<(), String> {
        let scale = self.scale;
        let px = |p: f64| (p * scale as f64).round() as f32;
        let r = Rect {
            min: g.bounds.min.map(px),
            max: g.bounds.max.map(px),
        };
        let c = self.theme.colors;
        let hit = Hit {
            widget: id,
            part: Part::Body,
        };
        let label = t.get::<Label>(id);
        let choice = t.get::<Choice>(id);
        let number = t.get::<NumberBox>(id);
        let text = t.get::<TextBox>(id);
        let button = t.get::<Button>(id);
        let enabled = t.node(id)?.properties.interactive() || label.is_some();
        let hovered = enabled && t.hovered() == Some(hit);
        let pressed = t.captured() == Some(hit) || (choice.is_some() && t.popup() == Some(id));
        let focused = t.focused() == Some(id);
        let draft = t.draft().filter(|_| focused);
        let error = draft.is_some_and(|d| d.error().is_some());
        let field = number.is_some() || text.is_some();
        let framed = field || (button.is_some() || choice.is_some()) && look.face != Face::Column;
        let ink = if !enabled {
            c.disabled
        } else if look.selected {
            Color::WHITE
        } else {
            match look.face {
                Face::Muted | Face::Empty => c.muted,
                Face::Error => c.error,
                _ => c.ink,
            }
        };
        let base = if pressed {
            Some(c.pressed)
        } else if look.selected {
            Some(c.active)
        } else if hovered && t.role(id) != Some(crate::input::Role::Group) {
            Some(c.hover)
        } else if field {
            Some(c.field)
        } else if framed {
            Some(c.button)
        } else {
            match look.face {
                Face::Panel => Some(c.panel),
                Face::Heading | Face::Column => Some(c.heading),
                _ => None,
            }
        };
        let edge = if error {
            c.error
        } else if focused {
            c.focus
        } else if hovered {
            c.grip
        } else {
            c.border
        };
        if let Some(fill) = base {
            if framed {
                self.rounded(r, 4. * scale, edge);
                let w = if focused || error {
                    (scale * 1.5).round()
                } else {
                    scale.round().max(1.)
                };
                self.rounded(
                    Rect {
                        min: r.min.map(|p| p + w),
                        max: r.max.map(|p| p - w),
                    },
                    (4. * scale - w).max(0.5),
                    fill,
                );
            } else {
                self.push(Op::Box(r, fill));
            }
        }
        if focused && !framed {
            self.rim(r, scale.round().max(1.), edge)
        }
        for (i, bar) in g.bars.iter().enumerate() {
            if let Some(bar) = bar {
                let active = |hit: Hit| {
                    hit.widget == id && matches!(hit.part,Part::Thumb(axis) if axis as usize==i)
                };
                let color = if t.captured().is_some_and(active) {
                    c.accent
                } else if t.hovered().is_some_and(active) {
                    c.muted
                } else {
                    c.grip
                };
                let mut grip = Rect::from(bar.thumb);
                grip.min[1 - i] += 2. * scale;
                grip.max[1 - i] -= 2. * scale;
                self.rounded(grip, 4. * scale, color);
            }
        }
        if let Some(divider) = g.divider {
            let hover = Hit {
                widget: id,
                part: Part::Divider,
            };
            self.push(Op::Box(
                divider.into(),
                if t.captured() == Some(hover) || t.hovered() == Some(hover) {
                    c.accent
                } else {
                    c.canvas
                },
            ));
        }

        let pad = self.theme.text_padding as f32 * scale;
        let mut area = r;
        area.min[0] += pad;
        area.max[0] -= pad;
        let cy = (r.min[1] + r.max[1]) * 0.5;
        if let Some(row) = t.get::<TreeRow>(id) {
            let step = self.theme.indent as f32 * scale;
            area.min[0] += step * row.depth as f32;
            if row.branch {
                self.arrow(
                    [area.min[0] + step * 0.4, cy],
                    if row.expanded {
                        Direction::Down
                    } else {
                        Direction::Right
                    },
                    ink,
                );
            }
            area.min[0] += step;
        }
        if let Some(icon) = look.icon {
            let x = area.min[0];
            let unit = scale * 8.;
            let color = if look.face == Face::Error || !enabled {
                ink
            } else if look.selected {
                Color::WHITE
            } else if field {
                c.muted
            } else {
                c.focus
            };
            self.push(Op::Icon(
                Rect {
                    min: [x, cy - unit],
                    max: [x + 2. * unit, cy + unit],
                },
                icon,
                color,
            ));
            area.min[0] += unit * 2. + pad;
        }
        if let Some(toggle) = t.get::<Toggle>(id) {
            let x = area.max[0];
            let a = [x - 22. * scale, cy];
            let b = [x - 8. * scale, cy];
            let on = toggle.checked;
            self.push(Op::Stroke(
                a,
                b,
                16. * scale,
                if on && enabled { c.accent } else { c.grip },
            ));
            let p = if on { b } else { a };
            self.push(Op::Stroke(
                p,
                p,
                11. * scale,
                if on && enabled { c.canvas } else { ink },
            ));
            area.max[0] -= 30. * scale + pad;
        }
        if choice.is_some() || look.descending.is_some() {
            let down = look.descending.unwrap_or_else(|| t.popup() != Some(id));
            self.arrow(
                [area.max[0] - 6. * scale, cy],
                if down { Direction::Down } else { Direction::Up },
                ink,
            );
            area.max[0] -= 18. * scale;
        }
        if let Some(d) = draft {
            return self.draft(id, d, area);
        }
        if let Some(row) = t.get::<TableRow>(id) {
            let mut left = r.min[0];
            for (i, cell) in row.cells.iter().enumerate() {
                let right =
                    if i + 1 == row.cells.len() {
                        r.max[0]
                    } else {
                        (left
                            + look.columns.get(i).copied().map(px).unwrap_or_else(|| {
                                (r.max[0] - left) / (row.cells.len() - i) as f32
                            }))
                        .min(r.max[0])
                    };
                area.max[0] = right - pad;
                self.label(
                    (id, i),
                    cell,
                    area,
                    look.face,
                    if i == 0 || look.selected {
                        ink
                    } else {
                        c.muted
                    },
                    false,
                )?;
                left = right;
                area.min[0] = left + pad;
            }
            return Ok(());
        }
        let value;
        let mut color = ink;
        let caption = if let Some(v) = number {
            value = v.value.to_string();
            &value
        } else if let Some(v) = text {
            if v.value.is_empty() {
                color = c.muted;
                &v.label
            } else {
                &v.value
            }
        } else if let Some(v) = choice {
            v.caption()
        } else if let Some(v) = label {
            &v.text
        } else if let Some(v) = button {
            &v.label
        } else if let Some(v) = t.get::<Toggle>(id) {
            &v.label
        } else if let Some(v) = t.get::<TreeRow>(id) {
            &v.label
        } else {
            return Ok(());
        };
        self.label(
            (id, 0),
            caption,
            area,
            look.face,
            color,
            look.face == Face::Empty || button.is_some() && framed && look.icon.is_none(),
        )
    }

    pub(super) fn menu(&mut self, t: &WidgetTree, menu: MenuLayout) -> Result<(), String> {
        let c = self.theme.colors;
        let item = t.get::<Choice>(menu.owner).unwrap();
        let bounds = Rect::from(menu.bounds);
        let pad = self.theme.text_padding as f32 * self.scale;
        let d = pad * 0.5;
        self.push(Op::Box(
            Rect {
                min: [bounds.min[0] - d, bounds.min[1]],
                max: bounds.max.map(|p| p + d),
            },
            Color([0, 0, 0, 90]),
        ));
        for i in menu.first..menu.first + menu.count {
            let hit = Hit {
                widget: menu.owner,
                part: Part::MenuItem(i),
            };
            let mut r = Rect::from(menu.row(i).unwrap());
            let active = i == menu.active;
            self.push(Op::Box(
                r,
                if t.captured() == Some(hit) {
                    c.pressed
                } else if t.hovered() == Some(hit) {
                    c.hover
                } else if active {
                    c.active
                } else {
                    c.heading
                },
            ));
            r.min[0] += pad;
            r.max[0] -= pad;
            if !item.commands {
                if i == item.index as usize {
                    let x = r.min[0] + pad * 0.6;
                    let y = (r.min[1] + r.max[1]) * 0.5;
                    self.push(Op::Stroke(
                        [x - d, y],
                        [x, y + d * 0.8],
                        2. * self.scale,
                        c.ink,
                    ));
                    self.push(Op::Stroke(
                        [x, y + d * 0.8],
                        [x + d * 1.6, y - d],
                        2. * self.scale,
                        c.ink,
                    ));
                }
                r.min[0] += pad * 2.4;
            }
            self.label(
                (menu.owner, i + 1),
                &item.items[i],
                r,
                Face::Normal,
                c.ink,
                false,
            )?;
        }
        self.rim(bounds, self.scale.round().max(1.), c.grip);
        Ok(())
    }
}
