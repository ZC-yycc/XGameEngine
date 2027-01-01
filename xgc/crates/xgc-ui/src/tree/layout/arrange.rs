use super::{
    gutters, Axis, Bounds, Damage, Flow, Geometry, LayoutSpec, LayoutStats, Length, Placement,
    Scrollbar, View, WidgetId, WidgetTree,
};

impl WidgetTree {
    /// 自顶向下排列。输入和子树都没变化时，不进入分支。
    pub(super) fn arrange_tree(&mut self, view: View, refresh: bool, stats: &mut LayoutStats) {
        let bounds = Bounds {
            min: [0.; 2],
            max: view.size.map(|n| n as f64 / view.scale),
        };
        let mut stack = vec![(
            self.root,
            Placement {
                bounds,
                clip: bounds.pixels(view.scale),
            },
        )];
        let mut boxes = Vec::new();
        while let Some((id, input)) = stack.pop() {
            let node = self.node(id).unwrap();
            if !refresh && !node.layout.arrange_dirty && node.layout.input == Some(input) {
                continue;
            }
            let spec = node.layout.spec;
            let (gap, padding) = self.spacing(id);
            let viewport = input.bounds.inset(padding, gutters(spec, view.theme));
            let visible = input.bounds.pixels(view.scale).intersect(input.clip);
            let content = viewport.pixels(view.scale).intersect(visible);
            let mut output = Geometry {
                bounds: input.bounds,
                visible,
                content,
                ..Default::default()
            };
            boxes.clear();
            match spec.flow {
                Flow::Row | Flow::Column => {
                    let axis = usize::from(spec.flow == Flow::Column);
                    self.linear(&node.children, axis, viewport, gap, spec.scroll, &mut boxes);
                }
                Flow::Stack => {
                    for &child in &node.children {
                        let mut rect = viewport;
                        for i in 0..2 {
                            rect.max[i] = rect.min[i]
                                + self.cross_length(child, i, viewport.size()[i], spec.scroll[i]);
                        }
                        boxes.push(rect);
                    }
                }
                Flow::Split { axis, ratio } if node.children.len() == 2 => {
                    let i = axis as usize;
                    let length = viewport.size()[i];
                    let grip = view.theme.divider.min(length);
                    let mut first = viewport;
                    first.max[i] = viewport.min[i] + (length - grip) * ratio;
                    let mut second = viewport;
                    second.min[i] = (first.max[i] + grip).min(viewport.max[i]);
                    let mut divider = viewport;
                    divider.min[i] = first.max[i];
                    divider.max[i] = second.min[i];
                    output.divider = Some(divider.pixels(view.scale).intersect(content));
                    boxes.extend([first, second]);
                }
                Flow::Split { .. } => boxes.resize(node.children.len(), viewport),
            }
            if spec.scroll != [false; 2] {
                let inner = input.bounds.inset(padding, [0.; 2]);
                output.scrolling(
                    view,
                    viewport,
                    inner,
                    &boxes,
                    node.layout.output.offset,
                    spec,
                );
            }
            for (&child, rect) in node.children.iter().zip(boxes.iter()).rev() {
                let bounds = Bounds {
                    min: std::array::from_fn(|i| rect.min[i] - output.offset[i]),
                    max: std::array::from_fn(|i| rect.max[i] - output.offset[i]),
                };
                stack.push((
                    child,
                    Placement {
                        bounds,
                        clip: content,
                    },
                ));
            }
            let changed = node.layout.output != output;
            let cache = &mut self.node_mut(id).unwrap().layout;
            cache.input = Some(input);
            cache.output = output;
            cache.arrange_dirty = false;
            if changed || refresh {
                self.queue(
                    id,
                    if refresh {
                        Damage::TEXT
                    } else {
                        Damage::LAYOUT
                    },
                );
            }
            stats.arranged += 1;
        }
    }

    fn cross_length(&self, child: WidgetId, axis: usize, room: f64, scroll: bool) -> f64 {
        let cache = &self.node(child).unwrap().layout;
        match cache.spec.length(axis) {
            Length::Fixed(v) => v,
            _ if scroll => room.max(cache.desired[axis]),
            _ => room,
        }
    }

    fn linear(
        &self,
        children: &[WidgetId],
        axis: usize,
        viewport: Bounds,
        gap: f64,
        scroll: [bool; 2],
        boxes: &mut Vec<Bounds>,
    ) {
        let cross = 1 - axis;
        let size = viewport.size();
        let mut fixed = gap * children.len().saturating_sub(1) as f64;
        let (mut natural, mut weight) = (0., 0.);
        for &id in children {
            let child = &self.node(id).unwrap().layout;
            match child.spec.length(axis) {
                Length::Fixed(v) => fixed += v,
                Length::Auto => natural += child.desired[axis],
                Length::Fill(w) => {
                    weight += w;
                    natural += child.desired[axis];
                }
            }
        }
        let room = (size[axis] - fixed).max(0.);
        let shrink = if !scroll[axis] && natural > room {
            room / natural
        } else {
            1.
        };
        let surplus = (room - natural).max(0.);
        let mut start = viewport.min[axis];
        for &id in children {
            let child = &self.node(id).unwrap().layout;
            let desired = child.desired[axis] * shrink;
            let length = match child.spec.length(axis) {
                Length::Fixed(n) => n,
                Length::Auto => desired,
                Length::Fill(w) => desired + surplus * (w / weight),
            };
            let mut rect = viewport;
            rect.min[axis] = start;
            rect.max[axis] = start + length;
            rect.max[cross] =
                rect.min[cross] + self.cross_length(id, cross, size[cross], scroll[cross]);
            boxes.push(rect);
            start = rect.max[axis] + gap;
        }
    }
}

impl Geometry {
    fn scrolling(
        &mut self,
        view: View,
        viewport: Bounds,
        inner: Bounds,
        children: &[Bounds],
        offset: [f64; 2],
        spec: LayoutSpec,
    ) {
        for axis in [Axis::Horizontal, Axis::Vertical] {
            let i = axis as usize;
            if !spec.scroll[i] {
                continue;
            }
            let end = children
                .iter()
                .fold(viewport.max[i], |max, b| max.max(b.max[i]));
            let range = end - viewport.max[i];
            self.max_scroll[i] = range;
            self.offset[i] = offset[i].clamp(0., range);
            let length = viewport.size()[i];
            if range <= 0. || length <= 0. {
                continue;
            }
            let cross = 1 - i;
            let mut track = viewport;
            track.min[cross] = viewport.max[cross];
            track.max[cross] = inner.max[cross];
            let grip = super::thumb_length(length, range, view.theme);
            let mut thumb = track;
            thumb.min[i] += (length - grip) * (self.offset[i] / range);
            thumb.max[i] = thumb.min[i] + grip;
            self.bars[i] = Some(Scrollbar {
                track: track.pixels(view.scale).intersect(self.visible),
                thumb: thumb.pixels(view.scale).intersect(self.visible),
            });
        }
    }
}
