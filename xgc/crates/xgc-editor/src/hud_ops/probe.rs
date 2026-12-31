//! 只运行游戏的布局、交互与焦点系统。试按不启动脚本，也不写入编辑世界。
use super::Source;
use crate::EditorState;
use xgc_base::EntityId;
use xgc_sim::{
    hit_test, ui_focus_order, System, UiFocusSystem, UiInteractionSystem, UiLayoutSystem,
};
use xgc_world::{HostUiInput, UiInteraction, UiPointerEdge, World};

pub(crate) struct Probe {
    source: Source,
    pub(crate) world: World,
    size: [u32; 2],
    pub(crate) order: Vec<EntityId>,
    pub(crate) focus_canvas: bool,
    pub(crate) result: Option<String>,
}

impl Probe {
    pub(crate) fn current(&self, state: &EditorState, size: [u32; 2]) -> bool {
        self.source.current(state) && self.size == size
    }

    /// 只有由同一试按结果引起的选择变化才延续这次键盘焦点。
    pub(crate) fn follow_selection(&mut self, state: &EditorState) {
        self.source.context = state.edit_context.clone();
    }

    pub(crate) fn size(&self) -> [u32; 2] {
        self.size
    }

    pub(crate) fn focus(&mut self, target: EntityId) {
        let k = self.world.key(target);
        self.world
            .for_each_mut::<UiInteraction>(|key, state| state.focused = Some(key) == k);
        self.result = None;
        self.focus_canvas = true;
    }

    pub(crate) fn new(
        state: &EditorState,
        size: [u32; 2],
        focus_canvas: bool,
    ) -> Result<Self, String> {
        let (source, mut world) = Source::preview(state)?;
        UiLayoutSystem {
            viewport: size.map(|n| n as f32),
        }
        .run(&mut world, 0.);
        let order = ui_focus_order(&world).into_iter().map(|t| t.id).collect();
        Ok(Self {
            source,
            world,
            size,
            order,
            focus_canvas,
            result: None,
        })
    }

    pub(crate) fn interaction(&self, id: EntityId) -> Option<UiInteraction> {
        self.world
            .get::<UiInteraction>(self.world.key(id)?)
            .copied()
    }

    pub(crate) fn cancel_press(&mut self) {
        self.world.set_ui_pointer_capture(None);
        self.world.set_host_ui_input(Default::default());
        UiInteractionSystem.run(&mut self.world, 0.);
    }

    pub(crate) fn apply(&mut self, input: HostUiInput) -> Option<EntityId> {
        let released = input
            .pointer_edges
            .iter()
            .any(|e| matches!(e, UiPointerEdge::Release(_)));
        let (nav, confirm) = (input.navigation.is_some(), input.confirm);
        let release_hit = input
            .pointer_edges
            .iter()
            .rev()
            .find_map(|edge| match edge {
                UiPointerEdge::Release(Some(p)) => {
                    hit_test(&self.world, *p).and_then(|k| self.world.entity(k))
                }
                _ => None,
            });
        self.world.set_host_ui_input(input);
        UiInteractionSystem.run(&mut self.world, 0.);
        UiFocusSystem.run(&mut self.world, 0.);
        if !released && !confirm && !nav {
            return None;
        }
        let clicked = self
            .order
            .iter()
            .copied()
            .find(|id| self.interaction(*id).is_some_and(|s| s.clicked));
        let focus = self
            .order
            .iter()
            .copied()
            .find(|id| self.interaction(*id).is_some_and(|s| s.focused));
        self.result = Some(if let Some(id) = clicked {
            if confirm {
                format!("Key activated #{id}")
            } else {
                format!("Clicked #{id}")
            }
        } else if nav || confirm {
            focus.map_or_else(|| "No focus target".into(), |id| format!("Focused #{id}"))
        } else if let Some(id) = release_hit.filter(|id| self.interaction(*id).is_none()) {
            format!("Blocked by #{id}")
        } else {
            "Click cancelled".into()
        });
        clicked.or_else(|| (nav || confirm).then_some(focus).flatten())
    }
}
