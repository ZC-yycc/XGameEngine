//! 工作区命令沿用控件树的按键归属。
use xgc_ui::input::{Keyboard, Shortcuts};

/// 菜单和 Ctrl+Shift+S 使用同一个另存入口，输入框、游戏与弹层优先。
pub fn save_as(
    owner: Keyboard,
    state: &mut crate::EditorState,
) -> Result<Option<crate::scene_ops::draft::Outcome>, String> {
    if owner.shortcuts() == Shortcuts::Editor {
        state.request_save_as().map(Some)
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use xgc_ui::input::{ButtonChange, Clicks, Drag, Keyboard, Shortcuts};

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
        let click = |c: &mut Clicks<u64>, id, x, time| {
            c.advance();
            c.twice(id, [x, 1.], time, 0.4, 5.)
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
        assert!(!clicks.twice(3, [3., 1.], 2.4, 0.4, 5.));
        assert!(click(&mut clicks, 3, 3., 2.5));
    }
}
