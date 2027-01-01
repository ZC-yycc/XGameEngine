//! 沿用项目的 16 单位图标轮廓。位置和线宽随目标尺寸等比缩放。
use super::{Color, DrawList, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    Previous,
    Next,
}

impl Icon {
    pub const ALL: [Self; 36] = [
        Self::Eye,
        Self::Light,
        Self::Pointer,
        Self::Cube,
        Self::Camera,
        Self::Pin,
        Self::Layers,
        Self::Folder,
        Self::Save,
        Self::New,
        Self::Delete,
        Self::Undo,
        Self::Redo,
        Self::Play,
        Self::Pause,
        Self::Step,
        Self::Stop,
        Self::Move,
        Self::Rotate,
        Self::Scale,
        Self::Snap,
        Self::Focus,
        Self::Full,
        Self::Search,
        Self::Details,
        Self::Code,
        Self::Sound,
        Self::Image,
        Self::Material,
        Self::File,
        Self::Refresh,
        Self::Edit,
        Self::Warning,
        Self::Close,
        Self::Previous,
        Self::Next,
    ];
}

impl DrawList<'_> {
    pub fn icon(&mut self, rect: impl Into<Rect>, icon: Icon, color: Color) {
        let rect = rect.into();
        if !rect.valid() {
            return;
        }
        let [w, h] = std::array::from_fn(|i| rect.max[i] - rect.min[i]);
        let unit = w.min(h) / 16.;
        let stroke = (unit * 1.35).max(1.);
        let at = |x: f32, y: f32| {
            [
                rect.min[0] + w * 0.5 + (x - 8.) * unit,
                rect.min[1] + h * 0.5 + (y - 8.) * unit,
            ]
        };
        let path = |draw: &mut Self, points: &[[f32; 2]]| {
            for p in points.windows(2) {
                draw.line(at(p[0][0], p[0][1]), at(p[1][0], p[1][1]), stroke, color);
            }
        };
        let ring = |draw: &mut Self, x, y, r: f32| {
            let point = |i| {
                let (s, c) = (std::f32::consts::TAU * i as f32 / 24.).sin_cos();
                at(x + c * r, y + s * r)
            };
            for i in 0..24 {
                draw.line(point(i), point(i + 1), stroke, color);
            }
        };
        let block = |draw: &mut Self, x, y, u, v| {
            draw.rect(
                Rect {
                    min: at(x, y),
                    max: at(u, v),
                },
                color,
            )
        };
        use Icon::*;
        match icon {
            Eye => {
                path(
                    self,
                    &[
                        [1., 8.],
                        [4., 4.5],
                        [8., 3.],
                        [12., 4.5],
                        [15., 8.],
                        [12., 11.5],
                        [8., 13.],
                        [4., 11.5],
                        [1., 8.],
                    ],
                );
                self.line(at(8., 8.), at(8., 8.), 4.6 * unit, color);
            }
            Light => {
                ring(self, 8., 8., 3.6);
                for i in 0..8 {
                    let (s, c) = (std::f32::consts::TAU * i as f32 / 8.).sin_cos();
                    self.line(
                        at(8. + c * 5.6, 8. + s * 5.6),
                        at(8. + c * 7.3, 8. + s * 7.3),
                        stroke,
                        color,
                    );
                }
            }
            Pointer => path(
                self,
                &[
                    [2., 1.],
                    [14., 8.],
                    [9., 9.],
                    [12., 14.],
                    [10., 15.],
                    [7., 10.],
                    [4., 13.],
                    [2., 1.],
                ],
            ),
            Cube => {
                path(
                    self,
                    &[
                        [8., 1.],
                        [14., 4.5],
                        [14., 11.5],
                        [8., 15.],
                        [2., 11.5],
                        [2., 4.5],
                        [8., 1.],
                    ],
                );
                path(self, &[[2., 4.5], [8., 8.], [14., 4.5]]);
                path(self, &[[8., 8.], [8., 15.]]);
            }
            Camera => {
                block(self, 1., 4., 10., 12.);
                self.triangle([at(9., 8.), at(15., 3.), at(15., 13.)], color);
            }
            Pin => {
                path(
                    self,
                    &[
                        [7., 2.],
                        [14., 9.],
                        [12., 9.],
                        [9., 12.],
                        [9., 14.],
                        [2., 7.],
                        [4., 7.],
                        [7., 4.],
                        [7., 2.],
                    ],
                );
                path(self, &[[5.5, 10.5], [1., 15.]]);
            }
            Layers => {
                path(self, &[[8., 1.], [15., 5.], [8., 9.], [1., 5.], [8., 1.]]);
                for y in [8., 11.] {
                    path(self, &[[1., y], [8., y + 4.], [15., y]]);
                }
            }
            Folder => {
                block(self, 1., 3., 7., 6.);
                block(self, 1., 5., 15., 13.);
            }
            Save => {
                path(
                    self,
                    &[
                        [2., 2.],
                        [11., 2.],
                        [14., 5.],
                        [14., 14.],
                        [2., 14.],
                        [2., 2.],
                    ],
                );
                path(self, &[[5., 2.], [5., 6.], [10., 6.], [10., 2.]]);
                path(self, &[[5., 14.], [5., 9.], [11., 9.], [11., 14.]]);
            }
            New => {
                block(self, 7., 2., 9., 14.);
                block(self, 2., 7., 14., 9.);
            }
            Delete => {
                path(self, &[[3., 5.], [4., 14.], [12., 14.], [13., 5.]]);
                block(self, 1., 3., 15., 4.5);
                block(self, 6., 1., 10., 3.);
            }
            Undo | Redo => {
                let x = |n: f32| if icon == Redo { 16. - n } else { n };
                self.triangle([at(x(1.), 6.), at(x(7.), 1.), at(x(7.), 11.)], color);
                path(
                    self,
                    &[
                        [x(6.), 6.],
                        [x(10.), 6.],
                        [x(13.), 8.],
                        [x(14.), 10.],
                        [x(14.), 14.],
                    ],
                );
            }
            Play | Step => {
                self.triangle([at(3., 1.5), at(13., 8.), at(3., 14.5)], color);
                if icon == Step {
                    block(self, 13., 2., 15., 14.);
                }
            }
            Pause => {
                block(self, 3., 2., 6.5, 14.);
                block(self, 9.5, 2., 13., 14.);
            }
            Stop => block(self, 2., 2., 14., 14.),
            Move => {
                path(self, &[[1., 8.], [15., 8.]]);
                path(self, &[[8., 1.], [8., 15.]]);
                for (a, b) in [(1., 4.), (15., 12.)] {
                    path(self, &[[b, 5.], [a, 8.], [b, 11.]]);
                    path(self, &[[5., b], [8., a], [11., b]]);
                }
            }
            Rotate | Refresh => {
                path(
                    self,
                    &[
                        [14., 7.],
                        [13., 4.],
                        [10., 2.],
                        [6., 2.],
                        [3., 4.],
                        [2., 8.],
                        [3., 12.],
                        [6., 14.],
                        [10., 14.],
                        [13., 12.],
                    ],
                );
                self.triangle([at(15., 9.), at(15., 3.), at(9., 8.)], color);
            }
            Scale => {
                path(
                    self,
                    &[[6., 3.], [2., 3.], [2., 14.], [13., 14.], [13., 10.]],
                );
                path(self, &[[6., 10.], [14., 2.]]);
                path(self, &[[8., 2.], [14., 2.], [14., 8.]]);
            }
            Snap => {
                for a in [4.5, 11.5] {
                    path(self, &[[a, 1.], [a, 15.]]);
                    path(self, &[[1., a], [15., a]]);
                }
            }
            Focus | Full => {
                for (a, b) in [(2., 6.), (14., 10.)] {
                    for (c, d) in [(2., 6.), (14., 10.)] {
                        path(self, &[[a, d], [a, c], [b, c]]);
                    }
                }
                if icon == Focus {
                    ring(self, 8., 8., 2.7);
                }
            }
            Search => {
                ring(self, 6.5, 6.5, 4.6);
                path(self, &[[10., 10.], [15., 15.]]);
            }
            Details => {
                for (y, x) in [(3., 6.), (8., 11.), (13., 4.)] {
                    path(self, &[[1., y], [15., y]]);
                    block(self, x - 1.5, y - 2., x + 1.5, y + 2.);
                }
            }
            Code => {
                path(self, &[[5., 4.], [1., 8.], [5., 12.]]);
                path(self, &[[11., 4.], [15., 8.], [11., 12.]]);
                path(self, &[[9., 2.], [7., 14.]]);
            }
            Sound => {
                for (x, h) in [(2., 2.), (5., 5.), (8., 7.), (11., 4.), (14., 2.)] {
                    path(self, &[[x, 8. - h], [x, 8. + h]]);
                }
            }
            Image | File => {
                path(
                    self,
                    &[
                        [1.5, 1.5],
                        [14.5, 1.5],
                        [14.5, 14.5],
                        [1.5, 14.5],
                        [1.5, 1.5],
                    ],
                );
                if icon == File {
                    for y in [5., 8., 11.] {
                        path(self, &[[4., y], [11., y]]);
                    }
                } else {
                    path(
                        self,
                        &[[2., 12.], [6., 7.], [9., 10.], [11., 8.], [14., 12.]],
                    );
                    self.line(at(11., 5.), at(11., 5.), 2.5 * unit, color);
                }
            }
            Material => {
                ring(self, 8., 8., 6.7);
                path(self, &[[4., 6.], [5., 4.5], [7., 3.7]]);
                path(
                    self,
                    &[[4., 11.], [7., 12.], [10., 11.], [12., 9.], [13., 6.]],
                );
            }
            Edit => {
                path(
                    self,
                    &[
                        [2., 14.],
                        [3., 10.],
                        [11.5, 1.5],
                        [14.5, 4.5],
                        [6., 13.],
                        [2., 14.],
                    ],
                );
                path(self, &[[9.5, 3.5], [12.5, 6.5]]);
            }
            Warning => {
                path(self, &[[8., 1.5], [15., 14.], [1., 14.], [8., 1.5]]);
                path(self, &[[8., 6.], [8., 9.]]);
                self.line(at(8., 11.5), at(8., 11.5), unit * 2., color);
            }
            Previous => path(self, &[[10.5, 3.], [5.5, 8.], [10.5, 13.]]),
            Next => path(self, &[[5.5, 3.], [10.5, 8.], [5.5, 13.]]),
            Close => {
                path(self, &[[3., 3.], [13., 13.]]);
                path(self, &[[3., 13.], [13., 3.]]);
            }
        }
    }
}
