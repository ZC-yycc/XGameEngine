//! 布局只存身份和比例。窄窗投影、隐藏和最大化不改原分隔线。
use super::{PanelId as Id, Place, Side};
use xgc_ui::layout::Axis;
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(remote = "Axis")]
enum Direction {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Node {
    Tabs {
        ids: Vec<Id>,
        active: Id,
    },
    Split {
        #[serde(with = "Direction")]
        axis: Axis,
        ratio: f64,
        first: Box<Node>,
        second: Box<Node>,
    },
}

impl Node {
    pub(super) fn group(ids: &[Id]) -> Self {
        Self::Tabs {
            ids: ids.to_vec(),
            active: ids[0],
        }
    }

    pub(super) fn split(self, axis: Axis, ratio: f64, other: Self) -> Self {
        Self::Split {
            axis,
            ratio,
            first: Box::new(self),
            second: Box::new(other),
        }
    }

    fn alongside(self, side: Side, id: Id, share: f64) -> Self {
        let new = Self::group(&[id]);
        match side {
            Side::Left => new.split(Axis::Horizontal, share, self),
            Side::Right => self.split(Axis::Horizontal, 1. - share, new),
            Side::Above => new.split(Axis::Vertical, share, self),
            Side::Below => self.split(Axis::Vertical, 1. - share, new),
        }
    }

    fn collect(&self, visible: bool, out: &mut Vec<Id>) {
        match self {
            Self::Tabs { ids, active } => {
                if visible {
                    out.push(*active)
                } else {
                    out.extend(ids)
                }
            }
            Self::Split { first, second, .. } => {
                first.collect(visible, out);
                second.collect(visible, out);
            }
        }
    }

    pub fn tabs(&self) -> Vec<Id> {
        let mut out = Vec::new();
        self.collect(false, &mut out);
        out
    }

    pub fn visible(&self) -> Vec<Id> {
        let mut out = Vec::new();
        self.collect(true, &mut out);
        out
    }

    pub fn contains(&self, id: Id) -> bool {
        match self {
            Self::Tabs { ids, .. } => ids.contains(&id),
            Self::Split { first, second, .. } => first.contains(id) || second.contains(id),
        }
    }

    pub(super) fn activate(&mut self, id: Id) -> bool {
        match self {
            Self::Tabs { ids, active } if ids.contains(&id) => {
                *active = id;
                true
            }
            Self::Tabs { .. } => false,
            Self::Split { first, second, .. } => first.activate(id) || second.activate(id),
        }
    }

    /// 去掉空组并折叠只剩一边的分割。活动项消失时优先选右邻。
    pub(super) fn filter(self, keep: &impl Fn(Id) -> bool) -> Option<Self> {
        match self {
            Self::Tabs { mut ids, active } => {
                let next = ids
                    .iter()
                    .copied()
                    .skip_while(|&id| id != active)
                    .find(|&id| keep(id));
                ids.retain(|&id| keep(id));
                let active = next.or_else(|| ids.last().copied())?;
                Some(Self::Tabs { ids, active })
            }
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => match (first.filter(keep), second.filter(keep)) {
                (Some(a), Some(b)) => Some(a.split(axis, ratio, b)),
                (a, b) => a.or(b),
            },
        }
    }

    // 调用者已在删除源项之前核对目标。按身份重新找位置，避免同组右移时下标偏一。
    pub(super) fn insert(self, id: Id, place: Place) -> Self {
        let target = match place {
            Place::Edge(_, side) => return self.alongside(side, id, 0.25),
            Place::Split(target, _) | Place::Before(target) | Place::After(target) => target,
        };
        match self {
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                if first.contains(target) {
                    first.insert(id, place).split(axis, ratio, *second)
                } else {
                    first.split(axis, ratio, second.insert(id, place))
                }
            }
            Self::Tabs { .. } if matches!(place, Place::Split(..)) => {
                let Place::Split(_, side) = place else {
                    unreachable!()
                };
                self.alongside(side, id, 0.5)
            }
            Self::Tabs { mut ids, .. } => {
                let at = ids.iter().position(|&x| x == target).unwrap();
                ids.insert(at + usize::from(matches!(place, Place::After(_))), id);
                Self::Tabs { ids, active: id }
            }
        }
    }

    /// 两个边界项共同标识分隔线。视图折叠后仍能定位到原树的同一条边。
    pub(super) fn resize(&mut self, a: Id, b: Id, value: f64) -> bool {
        let Self::Split {
            ratio,
            first,
            second,
            ..
        } = self
        else {
            return false;
        };
        if first.contains(a) && second.contains(b) {
            *ratio = value;
            true
        } else {
            first.resize(a, b, value) || second.resize(a, b, value)
        }
    }

    /// 保留原页签顺序。空间不足的分支只在当前窗口合并显示，优先展开最近激活项。
    pub(super) fn fit(self, size: [f64; 2], divider: f64, focus: Option<Id>) -> Self {
        let Self::Split {
            axis,
            ratio,
            first,
            second,
        } = self
        else {
            return self;
        };
        let i = axis as usize;
        let length = (size[i] - divider).max(0.);
        let minimum = [228., 138.][i];
        if length < 2. * minimum {
            let mut ids = first.tabs();
            ids.extend(second.tabs());
            let active = focus
                .filter(|id| ids.contains(id))
                .unwrap_or_else(|| first.visible()[0]);
            return Self::Tabs { ids, active };
        }
        let mut a = size;
        let mut b = size;
        a[i] = (length * ratio).clamp(minimum, length - minimum);
        b[i] = length - a[i];
        first
            .fit(a, divider, focus)
            .split(axis, a[i] / length, second.fit(b, divider, focus))
    }
}
