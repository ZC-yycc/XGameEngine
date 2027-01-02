//! Game 使用独立渲染尺寸。文字、选择和开关由保留树负责，检查线只参与最后合成。
use super::*;
use crate::game_view::{GameView, Pan, Placement, Zoom};
use xgc_ui::{
    draw::{Color, DrawList, Rect},
    input::MouseButton,
    layout::{Flow, LayoutSpec, Length, Pixels, Theme},
    native::ViewInput,
    visual::ViewportPaint,
    Choice, Container, Label, Toggle,
};

#[cfg(test)]
mod tests;

const SIZES: [([u32; 2], &str); 8] = [
    (xgc_sim::DEFAULT_UI_VIEWPORT, "16:9"),
    ([1920, 1080], "16:9"),
    ([1560, 720], "19.5:9"),
    ([1024, 768], "4:3"),
    ([720, 720], "1:1"),
    ([768, 1024], "3:4"),
    ([720, 1280], "9:16"),
    ([720, 1560], "9:19.5"),
];
const SCALES: [(Zoom, &str); 6] = [
    (Zoom::Fit(100), "Fit"),
    (Zoom::Fit(75), "75% of fit"),
    (Zoom::Fit(50), "50% of fit"),
    (Zoom::Fit(25), "25% of fit"),
    (Zoom::Pixels(1), "1:1 pixels"),
    (Zoom::Pixels(2), "2:1 pixels"),
];

/// 控件随正文跨窗转移。重新装配布局时从当前文档读取选择。
pub(super) struct Tools {
    pub row: Id,
    pub size: Id,
    pub zoom: Id,
    pub safe: Id,
    pub status: Id,
    pub canvas: Id,
}
impl Tools {
    pub fn mount(t: &mut Tree, body: Id, display: &Display) -> Result<Self, String> {
        let row = t.mount(
            body,
            Container {
                gap: 6.,
                padding: 4.,
            },
        )?;
        let mut resolution = Choice::new(
            "Render resolution",
            SIZES
                .iter()
                .map(|([w, h], aspect)| format!("{w} × {h}   {aspect}"))
                .collect(),
        );
        resolution.index = display.size as u32;
        let size = t.mount(row, resolution)?;
        let mut scale = Choice::new(
            "Display scale",
            SCALES.iter().map(|(_, s)| s.to_string()).collect(),
        );
        scale.index = SCALES
            .iter()
            .position(|(z, _)| *z == display.view.zoom)
            .unwrap() as u32;
        let zoom = t.mount(row, scale)?;
        let safe = t.mount(row, Toggle::new("Safe Area", display.view.safe))?;
        let status = t.mount(row, Label::default())?;
        let canvas = t.mount(body, Container::default())?;
        t.set_layout(
            canvas,
            LayoutSpec {
                height: Length::Fill(1.),
                ..Default::default()
            },
        )?;
        for (id, w) in [(size, 184.), (zoom, 112.), (safe, 130.)] {
            t.set_layout(
                id,
                LayoutSpec {
                    width: Length::Fixed(w),
                    ..Default::default()
                },
            )?;
        }
        Ok(Self {
            row,
            size,
            zoom,
            safe,
            status,
            canvas,
        })
    }

    pub fn arrange(&self, t: &mut Tree, width: f64, theme: Theme) -> Result<(), String> {
        // 分屏太窄时允许独立滚动工具栏，不裁掉最后一项，也不挤压图像的水平范围。
        let scroll = width < 446.;
        t.set_layout(
            self.row,
            LayoutSpec {
                height: Length::Fixed(
                    theme.control_height + 8. + if scroll { theme.scrollbar } else { 0. },
                ),
                flow: Flow::Row,
                scroll: [scroll, false],
                ..Default::default()
            },
        )?;
        // 工具栏放不下读数时将同一个标签移到下一行，保留开关和菜单的焦点。
        let narrow = width < 700.;
        if narrow {
            let body = t.parent(self.row)?.unwrap();
            t.move_to(self.status, body, 1)?;
        } else {
            t.move_to(self.status, self.row, 3)?;
        }
        t.set_layout(
            self.status,
            LayoutSpec {
                width: if narrow {
                    Length::Auto
                } else {
                    Length::Fill(1.)
                },
                height: if narrow {
                    Length::Fixed(theme.control_height)
                } else {
                    Length::Auto
                },
                ..Default::default()
            },
        )?;
        Ok(())
    }

    pub fn look(&self, id: Id, display: &Display) -> Option<Look<'static>> {
        let face = if id == self.row {
            Face::Panel
        } else if id == self.status {
            if display.outside.is_empty() {
                Face::Muted
            } else {
                Face::Error
            }
        } else {
            return None;
        };
        Some(Look {
            face,
            ..Default::default()
        })
    }
}

#[derive(Default)]
pub(super) struct Display {
    size: usize,
    view: GameView,
    pub texture: Option<native::Viewport>,
    pub placement: Option<Placement>,
    outside: Vec<[f32; 4]>,
}

impl Display {
    pub fn resolution(&self) -> [u32; 2] {
        SIZES[self.size].0
    }

    pub fn read(&mut self, t: &Tree, tools: &Tools) -> bool {
        let size = t.get::<Choice>(tools.size).unwrap().index as usize;
        let zoom = SCALES[t.get::<Choice>(tools.zoom).unwrap().index as usize].0;
        let safe = t.get::<Toggle>(tools.safe).unwrap().checked;
        let reset = self.size != size || self.view.zoom != zoom;
        let changed = reset || self.view.safe != safe;
        if reset {
            self.view.reset_pan();
            self.placement = None;
        }
        self.size = size;
        self.view.zoom = zoom;
        self.view.safe = safe;
        changed
    }
    pub fn cancel(&mut self) {
        self.view.cancel_pan();
    }

    /// 原生树按客户区物理像素派发。先取未裁剪的边界，再用实际可见范围限位。
    fn place(&mut self, t: &Tree, canvas: Id, pan: Pan) {
        let Some(g) = t.geometry(canvas) else {
            self.placement = None;
            self.cancel();
            return;
        };
        let scale = t.view_metrics().unwrap().1;
        let snap = |v: f64| (v * scale).round() as f32;
        let [x, y] = g.bounds.min.map(snap);
        let [right, bottom] = g.bounds.max.map(snap);
        let [left, top] = g.visible.min;
        let [w, h] = g.visible.size();
        self.placement = self.view.place(
            [x, y, right - x, bottom - y],
            [left as f32, top as f32, w as f32, h as f32],
            self.resolution(),
            1.,
            pan,
        );
    }

    pub fn prepare(
        &mut self,
        t: &mut Tree,
        tools: &Tools,
        world: &xgc_world::World,
    ) -> Result<bool, String> {
        self.place(
            t,
            tools.canvas,
            Pan {
                held: self.view.panning(),
                ..Default::default()
            },
        );
        self.outside.clear();
        let Some(p) = &self.placement else {
            return Ok(false);
        };
        let size = self.resolution();
        let status = if self.view.safe {
            self.view
                .inspect_safe_area(world, size, |r| self.outside.push(r));
            let [_, _, w, h] = GameView::safe_area(size);
            format!("{} outside  5% inset  {w}×{h}", self.outside.len())
        } else if matches!(self.view.zoom, Zoom::Pixels(_)) {
            "Middle-drag to pan".to_string()
        } else {
            format!("Display   {:.0}%", p.image[2] * 100. / size[0] as f32)
        };
        if t.get::<Label>(tools.status).unwrap().text != status {
            t.write(
                tools.status,
                &xgc_reflect::FieldPath::parse("label.text").unwrap(),
                xgc_reflect::Value::String(status),
            )?;
        }
        Ok(true)
    }

    /// 中键平移是作者手势。移动由设备层先记录坐标，不生成游戏输入。
    pub fn navigate(&mut self, t: &Tree, canvas: Id, event: ViewInput) -> bool {
        let keys = t.keyboard();
        if keys.overlay || keys.interrupted || keys.pointer_busy || keys.text {
            self.cancel();
            return false;
        }
        let held = self.view.panning();
        let pan = match event {
            ViewInput::Button(MouseButton::Middle, down, position)
                if held || down && matches!(self.view.zoom, Zoom::Pixels(_)) =>
            {
                Pan {
                    position,
                    pressed: down,
                    held: down,
                }
            }
            ViewInput::Move(Some(at)) if held => Pan {
                position: Some(at),
                pressed: false,
                held: true,
            },
            ViewInput::Move(None) if held => {
                self.cancel();
                return false;
            }
            ViewInput::Button(..) | ViewInput::Wheel(..) | ViewInput::Touch(..) if held => {
                return true
            }
            _ => return false,
        };
        self.place(t, canvas, pan);
        held || self.view.panning()
    }
}

fn rect([x, y, w, h]: [f32; 4]) -> Rect {
    Rect {
        min: [x, y],
        max: [x + w, y + h],
    }
}

impl ViewportPaint for Display {
    fn paint<'a>(&'a self, list: &mut DrawList<'a>, area: Pixels, theme: Theme) {
        list.rect(area, Color::rgb(0, 0, 0));
        let (Some(p), Some(texture)) = (&self.placement, &self.texture) else {
            return;
        };
        let image = rect(p.image);
        match self.view.zoom {
            Zoom::Fit(_) => list.viewport(image, texture.image()),
            Zoom::Pixels(_) => list.pixel_viewport(image, texture.image()),
        }
        if !self.view.safe {
            return;
        }
        let snap = |n: f32| n.round() as u32;
        let visible = rect(p.visible);
        list.clipped(
            Pixels {
                min: visible.min.map(snap),
                max: visible.max.map(snap),
            },
            |out| {
                let safe = rect(p.project(GameView::safe_area(self.resolution())));
                let [x, y] = image.min;
                let [r, b] = image.max;
                let [l, t] = safe.min;
                let [u, v] = safe.max;
                for (min, max) in [
                    ([x, y], [l, b]),
                    ([u, y], [r, b]),
                    ([l, y], [u, t]),
                    ([l, v], [u, b]),
                ] {
                    out.rect(Rect { min, max }, Color([0, 0, 0, 95]));
                }
                let mut frame = |bounds: Rect, ink| {
                    let [x, y] = bounds.min;
                    let [r, b] = bounds.max;
                    for (a, b) in [
                        ([x, y], [r, y]),
                        ([r, y], [r, b]),
                        ([r, b], [x, b]),
                        ([x, b], [x, y]),
                    ] {
                        out.line(a, b, 3., theme.colors.canvas);
                        out.line(a, b, 1.5, ink);
                    }
                };
                frame(safe, theme.colors.focus);
                for outside in &self.outside {
                    frame(rect(p.project(*outside)), theme.colors.error);
                }
            },
        );
    }
}
