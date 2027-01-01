//! 工作区的输入归属。一次拖放只允许向一个目标提交，窗口层只负责取样与命中。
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
    /// 菜单和 Ctrl+Shift+S 使用同一个另存入口，输入框、游戏与弹层优先。
    pub fn save_as(
        self,
        state: &mut crate::EditorState,
    ) -> Result<Option<crate::scene_ops::draft::Outcome>, String> {
        if self.shortcuts() == Shortcuts::Editor {
            state.request_save_as().map(Some)
        } else {
            Ok(None)
        }
    }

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
struct Hit {
    target: u64,
    point: [f32; 2],
    time: f64,
}

#[derive(Clone, Copy, Default)]
pub struct Clicks {
    previous: Option<Hit>,
    current: Option<Hit>,
}

impl Clicks {
    /// 每次实际点击只推进一次。没有双击动作的控件同样会打断连击。
    pub fn advance(&mut self) {
        self.previous = self.current.take();
    }

    pub fn twice(
        &mut self,
        target: u64,
        point: [f32; 2],
        time: f64,
        paired: bool,
        delay: f64,
        distance: f32,
    ) -> bool {
        let twice = paired
            || self.previous.is_some_and(|hit| {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_is_unique_and_cancellation_wins() {
        let pos = [575., 243.];
        use ButtonChange::*;
        let end = PrimaryUp(pos);
        assert_eq!(Drag::resolve(false, true, [].into_iter()), Drag::Held);
        assert_eq!(
            Drag::resolve(false, false, [end].into_iter()),
            Drag::Release(pos)
        );
        for events in [
            vec![],
            vec![Other],
            vec![end, Other],
            vec![Other, end],
            vec![end, end],
            vec![PrimaryUp([f32::NAN, 2.])],
        ] {
            assert_eq!(
                Drag::resolve(false, false, events.into_iter()),
                Drag::Cancel
            );
        }
        assert_eq!(Drag::resolve(true, true, [].into_iter()), Drag::Cancel);
        assert_eq!(Drag::resolve(true, false, [end].into_iter()), Drag::Cancel);
        assert_eq!(Drag::resolve(false, true, [end].into_iter()), Drag::Cancel);
    }

    #[test]
    fn menu_capture_and_focus_loss_override_editor_and_game() {
        use Shortcuts::*;
        for game in [false, true] {
            let k = Keyboard {
                game,
                ..Default::default()
            };
            assert_eq!(
                Keyboard {
                    interrupted: true,
                    ..k
                }
                .shortcuts(),
                Blocked
            );
            assert_eq!(
                Keyboard {
                    pointer_busy: true,
                    ..k
                }
                .shortcuts(),
                Blocked
            );
            assert_eq!(Keyboard { overlay: true, ..k }.shortcuts(), Blocked);
            assert_eq!(Keyboard { text: true, ..k }.shortcuts(), Blocked);
            assert_eq!(k.shortcuts(), if game { Game } else { Editor });
        }
    }

    #[test]
    fn double_click_requires_the_same_target_in_time_and_space() {
        let mut clicks = Clicks::default();
        let click = |c: &mut Clicks, id, x, time| {
            c.advance();
            c.twice(id, [x, 1.], time, false, 0.4, 5.)
        };
        assert!(!click(&mut clicks, 1, 3., 1.));
        assert!(!click(&mut clicks, 2, 3., 1.1));
        assert!(!click(&mut clicks, 2, 9., 1.2));
        assert!(!click(&mut clicks, 2, 9., 2.));
        assert!(!click(&mut clicks, 2, 9., 1.9));
        assert!(click(&mut clicks, 2, 10., 2.1));
        assert!(!click(&mut clicks, 2, 10., 2.2));
        clicks.advance();
        assert!(!click(&mut clicks, 2, 10., 2.3));
        clicks.advance();
        assert!(clicks.twice(3, [3., 1.], 2.4, true, 0.4, 5.));
    }
}
