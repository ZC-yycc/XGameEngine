//! 控件和应用共用输入归属与手势规则。一次拖放只允许向一个目标提交，窗口层只负责取样与命中。
#[derive(Clone, Copy)]
pub enum ButtonChange {
    PrimaryUp([f32; 2]),
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Drag {
    Held,
    Release([f32; 2]),
    Cancel,
}

impl Drag {
    /// 只接收捕获后的按钮变化。唯一有效的结束事件是主键释放。
    /// 悬停独立传递，不得挪动落点。失焦、取消或交错按键都不能猜测写入位置。
    pub fn resolve(
        interrupted: bool,
        primary_down: bool,
        mut buttons: impl Iterator<Item = ButtonChange>,
    ) -> Self {
        if interrupted {
            return Self::Cancel;
        }
        match buttons.next() {
            None if primary_down => Self::Held,
            Some(ButtonChange::PrimaryUp(point))
                if !primary_down
                    && point.into_iter().all(f32::is_finite)
                    && buttons.next().is_none() =>
            {
                Self::Release(point)
            }
            _ => Self::Cancel,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcuts {
    Blocked,
    Game,
    Editor,
}

#[derive(Clone, Copy, Default)]
pub struct Keyboard {
    pub interrupted: bool,
    pub pointer_busy: bool,
    pub overlay: bool,
    pub game: bool,
    pub text: bool,
}

impl Keyboard {
    /// 即使失焦后在同一帧重新取得焦点，也不能把该帧按键交给场景。
    pub fn shortcuts(self) -> Shortcuts {
        if self.interrupted || self.pointer_busy || self.overlay || self.text {
            Shortcuts::Blocked
        } else if self.game {
            Shortcuts::Game
        } else {
            Shortcuts::Editor
        }
    }
}

#[derive(Clone, Copy)]
struct Hit<T> {
    target: T,
    point: [f32; 2],
    time: f64,
}

#[derive(Clone, Copy)]
pub struct Clicks<T> {
    previous: Option<Hit<T>>,
    current: Option<Hit<T>>,
}

impl<T> Default for Clicks<T> {
    fn default() -> Self {
        Self {
            previous: None,
            current: None,
        }
    }
}

impl<T: Copy + Eq> Clicks<T> {
    pub(super) fn latest_matches(&self, matches: impl Fn(T) -> bool) -> bool {
        self.current
            .or(self.previous)
            .is_some_and(|hit| matches(hit.target))
    }

    /// 每次实际点击只推进一次。没有双击动作的控件同样会打断连击。
    pub fn advance(&mut self) {
        self.previous = self.current.take();
    }

    pub fn twice(
        &mut self,
        target: T,
        point: [f32; 2],
        time: f64,
        delay: f64,
        distance: f32,
    ) -> bool {
        let twice = self.previous.is_some_and(|hit| {
            hit.target == target
                && (0.0..=delay).contains(&(time - hit.time))
                && (point[0] - hit.point[0]).hypot(point[1] - hit.point[1]) <= distance
        });
        self.current = (!twice).then_some(Hit {
            target,
            point,
            time,
        });
        twice
    }
}
