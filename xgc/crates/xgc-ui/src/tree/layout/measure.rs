use super::{gutters, Flow, LayoutStats, Length, Theme, View, WidgetTree};

/// 控件测量与字体服务之间的窄接口。控件报告逻辑尺寸。
pub struct Measure<'a> {
    pub theme: &'a Theme,
    scale: f64,
    text: &'a mut dyn FnMut(&str, f64) -> [f64; 2],
    runs: &'a mut usize,
    invalid: bool,
}

impl Measure<'_> {
    pub fn text(&mut self, value: &str) -> [f64; 2] {
        *self.runs += 1;
        let size = (self.text)(value, self.theme.font_size * self.scale).map(|v| v / self.scale);
        // 在控件叠加内边距和最小行高前记录坏度量。
        self.invalid |= size.iter().any(|v| !(0.0..=f32::MAX as f64).contains(v));
        size
    }
}

impl WidgetTree {
    /// 自底向上测量。父节点的固定长度与子节点的自然需求分开处理。
    pub(super) fn measure_tree(
        &mut self,
        view: View,
        refresh: bool,
        text: &mut dyn FnMut(&str, f64) -> [f64; 2],
        stats: &mut LayoutStats,
    ) -> Result<(), String> {
        let mut stack = vec![(self.root, false)];
        while let Some((id, expanded)) = stack.pop() {
            let node = self.node(id)?;
            if !refresh && !node.layout.measure_dirty && node.layout.input.is_some() {
                continue;
            }
            if !expanded && !node.children.is_empty() {
                stack.push((id, true));
                stack.extend(node.children.iter().rev().map(|&child| (child, false)));
                continue;
            }
            let spec = node.layout.spec;
            let mut size = if node.properties.accepts_children() {
                let (gap, padding) = self.spacing(id);
                let mut total = [0.0_f64; 2];
                let gutters = gutters(spec, view.theme);
                let main = match spec.flow {
                    Flow::Row => Some(0),
                    Flow::Column => Some(1),
                    Flow::Stack => None,
                    Flow::Split { axis, .. } => Some(axis as usize),
                };
                for &child in &node.children {
                    let size = self.node(child)?.layout.desired;
                    for i in 0..2 {
                        if main == Some(i) {
                            total[i] += size[i];
                        } else {
                            total[i] = total[i].max(size[i]);
                        }
                    }
                }
                if let Some(i) = main {
                    let space = if matches!(spec.flow, Flow::Split { .. }) {
                        view.theme.divider
                    } else {
                        gap
                    };
                    total[i] += node.children.len().saturating_sub(1) as f64 * space;
                }
                std::array::from_fn(|i| total[i] + 2. * padding + gutters[i])
            } else {
                let mut measure = Measure {
                    theme: &view.theme,
                    scale: view.scale,
                    text,
                    runs: &mut stats.text_runs,
                    invalid: false,
                };
                let size = node.properties.measure(&mut measure);
                if measure.invalid || size.iter().any(|v| !(0.0..=f32::MAX as f64).contains(v)) {
                    return Err("Invalid control measurement.".into());
                }
                size
            };
            for (i, value) in size.iter_mut().enumerate() {
                if let Length::Fixed(n) = spec.length(i) {
                    *value = n;
                }
            }
            let cache = &mut self.node_mut(id)?.layout;
            cache.desired = size;
            cache.measure_dirty = false;
            stats.measured += 1;
        }
        Ok(())
    }
}
