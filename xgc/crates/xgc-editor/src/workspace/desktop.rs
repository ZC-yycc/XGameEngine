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
