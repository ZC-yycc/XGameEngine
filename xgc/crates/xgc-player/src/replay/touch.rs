//! 一次触屏会话可以有多根手指。录制文件用整数千分比保存压力，避免接受非有限值。
use super::*;
use std::collections::BTreeSet;
use xgc_host::window::TouchPhase;

#[derive(Default)]
pub(super) struct Contacts {
    active: BTreeSet<u64>,
    left: bool,
}

impl Contacts {
    pub(super) fn edge(
        &mut self,
        fields: &[&str],
        size: [u32; 2],
        line: usize,
    ) -> Result<Action, String> {
        let [w, h] = size;
        let coord = |s: &str, max: u32| {
            s.parse::<u32>()
                .ok()
                .filter(|&n| n < max)
                .ok_or_else(|| format!("回放第 {line} 行指针坐标须在 {w}×{h} 画面内"))
        };
        match fields {
            [_, "pointer", what, x, y] if self.active.is_empty() => {
                let button = match *what {
                    "move" => None,
                    "down" => Some(true),
                    "up" => Some(false),
                    _ => return Err(format!("回放第 {line} 行指针事件须为 down、move 或 up")),
                };
                if let Some(held) = button {
                    self.left = held;
                }
                Ok(Action::Pointer([coord(x, w)?, coord(y, h)?], button))
            }
            [_, "touch", id, what, x, y, force] if !self.left => {
                let id = id
                    .parse::<u64>()
                    .ok()
                    .filter(|&n| n <= i64::MAX as u64)
                    .ok_or_else(|| format!("回放第 {line} 行触点编号无效"))?;
                let pressure = force
                    .parse::<u16>()
                    .ok()
                    .filter(|&n| n <= 1000)
                    .ok_or_else(|| format!("回放第 {line} 行触摸压力须为 0 到 1000 的整数"))?;
                let phase = match *what {
                    "down" if self.active.insert(id) => TouchPhase::Start,
                    "move" if self.active.contains(&id) => TouchPhase::Move,
                    "up" if self.active.remove(&id) => TouchPhase::End,
                    "cancel" if self.active.remove(&id) => TouchPhase::Cancel,
                    _ => {
                        return Err(format!(
                            "回放第 {line} 行触点 {id} 未按下、重复按下或阶段无效"
                        ))
                    }
                };
                Ok(Action::Touch(
                    id,
                    phase,
                    [coord(x, w)?, coord(y, h)?],
                    pressure,
                ))
            }
            _ => Err(format!(
                "回放第 {line} 行指针格式错误，或鼠标和触摸同时占用指针"
            )),
        }
    }
}

#[test]
fn touch_replay_validates_ids_pressure_and_ownership() {
    for invalid in [
        "1 touch 7 up 10 12 0",
        "1 touch 2 down 1280 0 0",
        "1 touch -1 down 0 0 0",
        "1 touch 1 down 0 0 1001",
        "1 touch 1 down 0 0 NaN",
        "1 touch 1 down 0 0 12\n2 touch 1 down 2 2 1",
        "1 touch 1 down 0 0 12\n2 pointer down 2 3",
        "1 pointer down 12 24\n2 touch 1 down 0 0 1",
    ] {
        assert!(
            Recording::parse(&format!("frames 2\n{invalid}")).is_err(),
            "{invalid}"
        );
    }
    let trace=Recording::parse("frames 4\n1 touch 7 down 15 20 100\n1 touch 21 down 11 12 1000\n2 touch 21 move 300 400 100\n2 touch 7 cancel 30 40 0\n3 touch 21 up 100 200 0\n4 pointer down 420 522").unwrap();
    let mut input = WindowInput::default();
    for edge in trace.edges {
        edge.action.feed(&mut input);
    }
    use xgc_world::UiPointerEdge::{Press, Release};
    assert!(matches!(
        input.take_ui_input().pointer_edges.as_slice(),
        [
            Press(Some([15., 20.])),
            Release(None),
            Press(Some([420., 522.]))
        ]
    ));
}
