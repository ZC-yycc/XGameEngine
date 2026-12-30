//! 只隔离命名动作和轴。脚本仍可查询实际设备状态以实现录入等功能。
use xgc_script::ScriptRuntime;
use xgc_sim::{InputEdge, InputMap, InputState};

/// 切换游戏内菜单时记住之前按住的输入。消费旧释放，但同一步的下一次按下仍然有效。
#[derive(Default)]
pub(super) struct InputGate {
    held: InputState,
}

impl InputGate {
    pub fn capture(&mut self, state: &InputState) {
        self.held.clone_from(state);
        if self.held.pad.as_ref().is_some_and(|p| p.is_neutral()) {
            self.held.pad = None;
        }
    }

    pub fn apply(
        &mut self,
        runtime: &mut ScriptRuntime,
        map: &InputMap,
        state: &InputState,
        edges: &[InputEdge],
    ) {
        if self.held.keys.is_empty() && self.held.mouse.is_empty() && self.held.pad.is_none() {
            apply(runtime, map, state, edges, state.modifiers());
            return;
        }
        let mut visible = state.clone();
        let mut fresh = Vec::new();
        for &edge in edges {
            match edge {
                InputEdge::Key { code, pressed, .. } if self.held.keys.contains(&code) => {
                    if !pressed {
                        self.held.keys.remove(&code);
                    }
                }
                InputEdge::Mouse { button, pressed } if self.held.mouse.contains(&button) => {
                    if !pressed {
                        self.held.mouse.remove(&button);
                    }
                }
                InputEdge::Pad { .. } if self.held.pad.is_some() => {}
                _ => fresh.push(edge),
            }
        }
        self.held.keys.retain(|key| visible.keys.remove(key));
        self.held
            .mouse
            .retain(|button| visible.mouse.remove(button));
        if self.held.pad.is_some() && visible.pad.take().is_none_or(|p| p.is_neutral()) {
            self.held.pad = None;
        }
        apply(runtime, map, &visible, &fresh, state.modifiers());
    }
}

fn apply(
    runtime: &mut ScriptRuntime,
    map: &InputMap,
    state: &InputState,
    edges: &[InputEdge],
    modifiers: [bool; 3],
) {
    let paused = runtime.game_paused();
    for name in map.actions.keys() {
        let action = if map.context(name).active(paused) {
            map.action_with_modifiers(name, state, edges, modifiers)
        } else {
            Default::default()
        };
        runtime.set_action_input(name, action.down, action.pressed, action.released);
    }
    for name in map.axes.keys() {
        let value = if map.context(name).active(paused) {
            map.axis_with_modifiers(name, state, modifiers)
        } else {
            0.
        };
        runtime.set_axis(name, value);
    }
}
