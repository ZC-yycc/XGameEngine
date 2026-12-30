//! 固定步的 UI 布局写回、命中测试与焦点导航。

use std::cell::RefCell;
use std::collections::HashMap;

use xgc_base::{EntityId, EntityKey};
use xgc_world::{
    Component, Parent, UiElement, UiInput, UiInteraction, UiLayout, UiLayoutTree, UiPointerEdge,
    World,
};

use super::{System, SystemAccess};

pub const DEFAULT_UI_VIEWPORT: [u32; 2] = [1280, 720];

#[derive(Clone, Copy, Debug)]
pub struct UiLayoutSystem {
    pub viewport: [f32; 2],
}

impl Default for UiLayoutSystem {
    fn default() -> Self {
        Self {
            viewport: DEFAULT_UI_VIEWPORT.map(|length| length as f32),
        }
    }
}

thread_local! {
    // 同线程的模拟实例共用容量，切换世界时由 resolve 重读全部布局输入。
    static LAYOUT_TREE: RefCell<UiLayoutTree> = RefCell::new(UiLayoutTree::default());
}

impl System for UiLayoutSystem {
    fn runs_when_paused(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "ui_layout"
    }

    fn access(&self) -> SystemAccess {
        SystemAccess {
            reads: vec![UiElement::ID, Parent::ID],
            writes: vec![UiLayout::ID],
        }
    }

    fn run(&mut self, world: &mut World, _dt: f32) {
        LAYOUT_TREE.with_borrow_mut(|tree| {
            let viewport = world
                .host_ui_input()
                .and_then(|input| input.viewport)
                .map_or(self.viewport, |size| size.map(|v| v as f32));
            tree.resolve(world, viewport);
            for (key, result) in tree.resolved() {
                if let Some(layout) = world.get_mut::<UiLayout>(key) {
                    *layout = result;
                }
            }
        });
    }
}

/// 先结算指针，再把本帧悬停、按下和点击写给脚本。
#[derive(Clone, Copy, Debug, Default)]
pub struct UiInteractionSystem;

impl System for UiInteractionSystem {
    fn runs_when_paused(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "ui_interaction"
    }

    fn access(&self) -> SystemAccess {
        SystemAccess {
            reads: vec![UiElement::ID, UiInput::ID, UiLayout::ID],
            writes: vec![UiInteraction::ID],
        }
    }

    fn run(&mut self, world: &mut World, _dt: f32) {
        if let Some(input) = world.host_ui_input() {
            update_pointer(world, input.position, input.primary_down);
            return;
        }
        // 场景/Agent 可直接写入一次点击，用同一调度实现确定性回放。
        let input = world.authored_ui_input();
        let cursor = input.and_then(|input| {
            (input.cursor[0] >= 0.0 && input.cursor[1] >= 0.0).then_some(input.cursor)
        });
        let click = input.is_some_and(|input| input.click);
        let mut interactable = HashMap::new();
        world.for_each::<UiElement>(|key, element| {
            interactable.insert(key, element.interactable);
        });
        world.for_each2_mut::<UiLayout, UiInteraction>(|key, layout, state| {
            let hovered = cursor.is_some_and(|point| {
                interactable.get(&key).copied().unwrap_or(false)
                    && layout.visible
                    && contains(layout.rect, point)
                    && contains(layout.clip, point)
            });
            state.hovered = hovered;
            state.pressed = hovered && click;
            state.clicked = hovered && click;
        });
    }
}

fn update_pointer(world: &mut World, position: Option<[f32; 2]>, down: bool) {
    world.for_each_mut::<UiInteraction>(|_, state| {
        state.hovered = false;
        state.pressed = false;
        state.clicked = false;
    });

    let mut capture = world.ui_pointer_capture().filter(|&key| {
        world
            .get::<UiElement>(key)
            .is_some_and(|element| element.interactable)
            && world
                .get::<UiLayout>(key)
                .is_some_and(|layout| layout.visible)
    });
    for edge in world.take_ui_pointer_edges() {
        match edge {
            UiPointerEdge::Press(point) => {
                capture = point.and_then(|point| hit_test(world, point));
            }
            UiPointerEdge::Release(point) => {
                let clicked = capture.take().filter(|&target| {
                    point.and_then(|point| hit_test(world, point)) == Some(target)
                });
                if let Some(state) = clicked.and_then(|key| world.get_mut::<UiInteraction>(key)) {
                    state.clicked = true;
                }
            }
        }
    }
    if !down {
        capture = None;
    }
    world.set_ui_pointer_capture(capture);

    if let Some(state) = position
        .and_then(|point| hit_test(world, point))
        .and_then(|key| world.get_mut::<UiInteraction>(key))
    {
        state.hovered = true;
    }
    if let Some(state) = capture.and_then(|key| world.get_mut::<UiInteraction>(key)) {
        state.pressed = true;
    }
}

fn nav_from(value: &str) -> Option<UiNav> {
    match value {
        "tab" => Some(UiNav::Tab),
        "up" => Some(UiNav::Up),
        "down" => Some(UiNav::Down),
        "left" => Some(UiNav::Left),
        "right" => Some(UiNav::Right),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiNav {
    Tab,
    Up,
    Down,
    Left,
    Right,
}

/// 焦点导航：Tab 循环，方向键按几何选邻；`confirm` 同时点击。
#[derive(Clone, Copy, Debug, Default)]
pub struct UiFocusSystem;

impl System for UiFocusSystem {
    fn runs_when_paused(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "ui_focus"
    }

    fn access(&self) -> SystemAccess {
        SystemAccess {
            reads: vec![UiElement::ID, UiInput::ID, UiLayout::ID, UiInteraction::ID],
            writes: vec![UiInput::ID, UiInteraction::ID],
        }
    }

    fn run(&mut self, world: &mut World, _dt: f32) {
        let Some((navigation, confirm)) = world.take_ui_navigation() else {
            return;
        };
        let nav = nav_from(navigation);
        if nav.is_none() && !confirm {
            return;
        }
        let focusable = ui_focus_order(world);
        if focusable.is_empty() {
            return;
        }
        let mut current = None;
        world.for_each::<UiInteraction>(|key, state| {
            if state.focused {
                current = world.entity(key);
            }
        });
        let current_index =
            current.and_then(|entity| focusable.iter().position(|target| target.id == entity));
        let target = match nav {
            Some(UiNav::Tab) => current_index.map_or(0, |index| (index + 1) % focusable.len()),
            Some(direction) => neighbor(&focusable, current_index, direction),
            None => current_index.unwrap_or(0),
        };
        let key = focusable[target].key;
        world.for_each_mut::<UiInteraction>(|_, state| {
            state.focused = false;
            if confirm {
                state.clicked = false;
            }
        });
        if let Some(state) = world.get_mut::<UiInteraction>(key) {
            state.focused = true;
            if confirm {
                state.clicked = true;
                state.pressed = true;
            }
        }
        world.consume_authored_ui_navigation();
    }
}

fn neighbor(focusable: &[UiFocusTarget], current: Option<usize>, nav: UiNav) -> usize {
    let Some(current) = current else {
        return 0;
    };
    let from = focusable[current].center;
    let mut best: Option<(f32, EntityId, usize)> = None;
    for (
        index,
        UiFocusTarget {
            id: entity, center, ..
        },
    ) in focusable.iter().enumerate()
    {
        if index == current {
            continue;
        }
        let dx = center[0] - from[0];
        let dy = center[1] - from[1];
        let (primary, perpendicular) = match nav {
            UiNav::Left if dx < 0.0 => (-dx, dy.abs()),
            UiNav::Right if dx > 0.0 => (dx, dy.abs()),
            UiNav::Up if dy < 0.0 => (-dy, dx.abs()),
            UiNav::Down if dy > 0.0 => (dy, dx.abs()),
            _ => continue,
        };
        let score = primary + perpendicular * 1.5;
        if best.is_none_or(|(best_score, best_entity, _)| {
            score < best_score || (score == best_score && *entity < best_entity)
        }) {
            best = Some((score, *entity, index));
        }
    }
    best.map(|(_, _, index)| index).unwrap_or(current)
}

/// 显式 Tab 顺序优先。方向导航仍使用布局中心，完全被裁剪的控件不能接收键盘焦点。
#[derive(Clone, Copy, Debug)]
pub struct UiFocusTarget {
    pub id: EntityId,
    key: EntityKey,
    tab_index: u32,
    center: [f32; 2],
}

pub fn ui_focus_order(world: &World) -> Vec<UiFocusTarget> {
    let mut targets = Vec::new();
    world.for_each::<UiInteraction>(|key, _| {
        let (Some(id), Some(element), Some(layout)) = (
            world.entity(key),
            world.get::<UiElement>(key),
            world.get::<UiLayout>(key),
        ) else {
            return;
        };
        if ui_hit_bounds(element, layout)
            .is_some_and(|[min, max]| min[0] < max[0] && min[1] < max[1])
        {
            let [x, y, w, h] = layout.rect;
            targets.push(UiFocusTarget {
                id,
                tab_index: element.tab_index,
                key,
                center: [x + w * 0.5, y + h * 0.5],
            });
        }
    });
    targets.sort_unstable_by_key(|t| (t.tab_index == 0, t.tab_index, t.id));
    targets
}

/// 指针检测使用含边界的左上、右下点。未挂交互组件的元素也可能挡住下面的按钮。
pub fn ui_hit_bounds(element: &UiElement, layout: &UiLayout) -> Option<[[f32; 2]; 2]> {
    let [x, y, w, h] = layout.rect;
    let [cx, cy, cw, ch] = layout.clip;
    if !(element.interactable && layout.visible && w > 0. && h > 0. && cw > 0. && ch > 0.) {
        return None;
    }
    let min = [x.max(cx), y.max(cy)];
    let max = [(x + w).min(cx + cw), (y + h).min(cy + ch)];
    (min[0] <= max[0] && min[1] <= max[1]).then_some([min, max])
}

/// 可见且可交互的元素中，持久编号最大的先响应。
pub fn hit_test(world: &World, point: [f32; 2]) -> Option<EntityKey> {
    let mut best: Option<(EntityId, EntityKey)> = None;
    world.for_each2::<UiElement, UiLayout>(|key, element, layout| {
        let Some([min, max]) = ui_hit_bounds(element, layout) else {
            return;
        };
        if !(point[0] >= min[0] && point[1] >= min[1] && point[0] <= max[0] && point[1] <= max[1]) {
            return;
        }
        let Some(entity) = world.entity(key) else {
            return;
        };
        if best.is_none_or(|(top, _)| entity > top) {
            best = Some((entity, key));
        }
    });
    best.map(|(_, key)| key)
}

fn contains(rect: [f32; 4], point: [f32; 2]) -> bool {
    point[0] >= rect[0]
        && point[1] >= rect[1]
        && point[0] <= rect[0] + rect[2]
        && point[1] <= rect[1] + rect[3]
}
