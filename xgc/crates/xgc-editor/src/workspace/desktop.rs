//! 桌面坐标为带符号的物理像素，保存值为相对显示器左上角的逻辑单位。
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq)]
pub struct Display {
    pub name: String,
    pub origin: [i32; 2],
    pub size: [u32; 2],
    pub scale: f64,
    pub primary: bool,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Bounds {
    pub origin: [i32; 2],
    pub size: [u32; 2],
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub display: String,
    pub offset: [f64; 2],
    pub size: [f64; 2],
}
fn valid(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(char::is_control)
}

impl Display {
    fn usable(&self) -> bool {
        valid(&self.name)
            && self.scale.is_finite()
            && (0.25..=16.).contains(&self.scale)
            && !self.size.contains(&0)
    }
    pub fn at(displays: &[Display], point: [i32; 2]) -> Option<&Self> {
        displays.iter().find(|m| {
            m.usable()
                && (0..2).all(|i| {
                    let offset = i64::from(point[i]) - i64::from(m.origin[i]);
                    (0..i64::from(m.size[i])).contains(&offset)
                })
        })
    }
}

impl Placement {
    pub(super) fn valid(&self) -> bool {
        valid(&self.display)
            && self.size.iter().all(|x| (1.0..=65536.).contains(x))
            && self
                .offset
                .iter()
                .all(|n| n.is_finite() && n.abs() <= 1_000_000.)
    }
    /// 放开页签时以目标屏换算落点。只有新拆出的浮窗才采用默认大小。
    pub(super) fn at_drop(
        displays: &[Display],
        point: [i32; 2],
        size: Option<[f64; 2]>,
    ) -> Option<Self> {
        let screen = Display::at(displays, point)?;
        let offset = std::array::from_fn(|i| {
            (f64::from(point[i]) - f64::from(screen.origin[i])) / screen.scale - [64., 42.][i]
        });
        Some(Self {
            display: screen.name.clone(),
            offset,
            size: size.unwrap_or([520., 560.]),
        })
    }

    pub fn capture(display: &Display, bounds: Bounds) -> Result<Self, String> {
        if !display.usable() {
            return Err("The display is unavailable.".into());
        }
        let value = Self {
            display: display.name.clone(),
            offset: std::array::from_fn(|i| {
                (f64::from(bounds.origin[i]) - f64::from(display.origin[i])) / display.scale
            }),
            size: bounds.size.map(|x| f64::from(x) / display.scale),
        };
        if !value.valid() {
            return Err("Restore the window before saving its position.".into());
        }
        Ok(value)
    }
    /// 屏幕消失时先选主屏。带边框窗口给标题栏和任务栏留空间，
    /// 无边框窗口允许使用整块屏幕，避免每次加载都缩小全屏客户区。
    pub fn resolve(&self, displays: &[Display], decorated: bool) -> Result<Bounds, String> {
        if !self.valid() {
            return Err("Invalid window position or size.".into());
        }
        let available = || displays.iter().filter(|m| m.usable());
        let m = available()
            .find(|m| m.name == self.display)
            .or_else(|| available().find(|m| m.primary))
            .or_else(|| available().next())
            .ok_or("No display is available.")?;
        let mut result = Bounds {
            origin: [0; 2],
            size: [0; 2],
        };
        for i in 0..2 {
            let margin = if decorated {
                ([24., 96.][i] * m.scale).ceil() as u32
            } else {
                0
            };
            let cap = m.size[i].saturating_sub(margin).max(1);
            result.size[i] =
                ((self.size[i].max([320., 200.][i]) * m.scale).round() as u32).clamp(1, cap);
            let x = (self.offset[i] * m.scale).round().clamp(
                0.,
                (m.size[i] - result.size[i] - margin.min(m.size[i] - result.size[i])) as f64,
            );
            result.origin[i] = m.origin[i].saturating_add(x as i32);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_a_resized_float_preserves_logical_size_and_fits_the_target() {
        let desk = Display {
            name: "Desk".into(),
            origin: [0, 0],
            size: [1920, 1080],
            scale: 1.,
            primary: true,
        };
        let left = Display {
            name: "Left".into(),
            origin: [-2560, -180],
            size: [2560, 1440],
            scale: 1.5,
            primary: false,
        };
        let displays = [desk, left];
        let point = [-8, 1252];
        let current = Placement::capture(
            &displays[0],
            Bounds {
                origin: [80, 56],
                size: [712, 656],
            },
        )
        .unwrap();
        let drop = |size| {
            Placement::at_drop(&displays, point, size)
                .unwrap()
                .resolve(&displays, true)
                .unwrap()
        };
        let moved = drop(Some(current.size));
        assert_eq!(
            moved,
            Bounds {
                origin: [-1104, 132],
                size: [1068, 984]
            }
        );
        assert_eq!(drop(None).size, [780, 840]);
        let saved = Placement::capture(&displays[1], moved).unwrap();
        assert_eq!(saved.resolve(&displays, true).unwrap(), moved);
        let back = Placement::at_drop(&displays, [1912, 1072], Some(saved.size)).unwrap();
        assert_eq!(
            back.resolve(&displays, true).unwrap(),
            Bounds {
                origin: [1184, 328],
                size: [712, 656]
            }
        );
        assert_eq!(
            drop(Some([2048., 1200.])),
            Bounds {
                origin: [-2560, -180],
                size: [2524, 1296]
            }
        );
        assert!(Placement::at_drop(&displays, [0, -1], None).is_none());
    }
}
