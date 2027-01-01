use super::*;
/// 预览和提交共用同一个矩形判定。提示区域使用窗口物理像素。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hint {
    pub place: Place,
    pub area: Pixels,
}

fn edge(r: Pixels, p: [u32; 2], margin: u32) -> Option<Side> {
    let lengths = [
        p[0] - r.min[0],
        r.max[0] - 1 - p[0],
        p[1] - r.min[1],
        r.max[1] - 1 - p[1],
    ];
    let (at, &distance) = lengths.iter().enumerate().min_by_key(|(_, x)| *x)?;
    (distance < margin).then_some([Side::Left, Side::Right, Side::Above, Side::Below][at])
}

fn portion(mut r: Pixels, side: Side, divisor: u32) -> Pixels {
    let [w, h] = r.size();
    match side {
        Side::Left => r.max[0] = r.min[0] + w / divisor,
        Side::Right => r.min[0] = r.max[0] - w / divisor,
        Side::Above => r.max[1] = r.min[1] + h / divisor,
        Side::Below => r.min[1] = r.max[1] - h / divisor,
    }
    r
}

impl Dock {
    pub fn hint(&self, t: &Tree) -> Option<Hint> {
        let (id, p) = (*self.pointer.borrow())?;
        self.target(t, id, p)
    }

    fn target_group(&self, t: &Tree, p: [u32; 2]) -> Option<&Group> {
        self.groups
            .iter()
            .find(|g| t.geometry(g.frame).is_some_and(|v| v.visible.contains(p)))
    }

    pub(in crate::workspace) fn target(&self, t: &Tree, id: Id, point: [f32; 2]) -> Option<Hint> {
        if self.zoomed || !point.into_iter().all(|x| x.is_finite() && x >= 0.) {
            return None;
        }
        let p = point.map(|x| x as u32);
        let all = t.geometry(self.root)?.visible;
        if !all.contains(p) {
            return None;
        }
        let scale = t.view_metrics()?.1;
        let group = self.target_group(t, p);
        if self.groups.is_empty() {
            return Some(Hint {
                place: Place::Edge(self.window, Side::Left),
                area: all,
            });
        }
        if let Some(g) = group {
            for &(dest, tab) in &g.tabs {
                let r = t.geometry(tab)?.visible;
                if r.contains(p) {
                    if dest == id {
                        return None;
                    }
                    let after = p[0] >= r.min[0] + r.size()[0] / 2;
                    let place = if after {
                        Place::After(dest)
                    } else {
                        Place::Before(dest)
                    };
                    let position = if after { r.max[0] } else { r.min[0] };
                    let mut area = r;
                    let line = scale.ceil() as u32;
                    area.min[0] = position.saturating_sub(line).max(all.min[0]);
                    area.max[0] = (position + line).min(all.max[0]);
                    return Some(Hint { place, area });
                }
            }
        }
        if let Some(side) = edge(all, p, (12. * scale).ceil() as u32) {
            return Some(Hint {
                place: Place::Edge(self.window, side),
                area: portion(all, side, 4),
            });
        }
        let group = group?;
        let r = t.geometry(group.frame)?.visible;
        if let Some(side) = edge(
            r,
            p,
            (r.size().into_iter().min()? / 4).min((80. * scale) as u32),
        ) {
            // 拆出当前页时，以留在组内的另一页定位原分组。
            let target = if id == group.active {
                group.tabs.iter().find(|(other, _)| *other != id)?.0
            } else {
                group.active
            };
            return Some(Hint {
                place: Place::Split(target, side),
                area: portion(r, side, 2),
            });
        }
        (group.active != id).then_some(Hint {
            place: Place::After(group.active),
            area: r,
        })
    }
}

impl Dock {
    /// 在视口合成之后绘制落点，不参与命中和焦点。
    pub fn paint_hint(&self, t: &Tree, out: &mut xgc_ui::draw::DrawList<'_>) {
        if let Some(hint) = self.hint(t) {
            hint.paint(t, out);
        }
    }
}

impl Hint {
    pub fn paint(self, t: &Tree, out: &mut xgc_ui::draw::DrawList<'_>) {
        let hint = self;
        let mut color = t.view_metrics().unwrap().2.colors.accent;
        if hint.area.size()[0] > 6 {
            color.0[3] = 94;
        }
        out.rect(hint.area, color);
    }
}
