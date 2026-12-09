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
            tree.resolve(world, self.viewport);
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
        let mut interactable = HashMap::new();
        world.for_each::<UiElement>(|key, element| {
            interactable.insert(key, element.interactable);
        });
        let mut focusable: Vec<(EntityId, xgc_base::EntityKey, [f32; 2])> = Vec::new();
        let mut current = None;
        world.for_each::<UiInteraction>(|key, state| {
            if state.focused {
                if let Some(entity) = world.entity(key) {
                    current = Some(entity);
                }
            }
            if !interactable.get(&key).copied().unwrap_or(false) {
                return;
            }
            let Some(layout) = world.get::<UiLayout>(key) else {
                return;
            };
            if !layout.visible {
                return;
            }
            if let Some(entity) = world.entity(key) {
                focusable.push((
                    entity,
                    key,
                    [
                        layout.rect[0] + layout.rect[2] * 0.5,
                        layout.rect[1] + layout.rect[3] * 0.5,
                    ],
                ));
            }
        });
        if focusable.is_empty() {
            return;
        }
        focusable.sort_by_key(|(entity, _, _)| *entity);
        let current_index =
            current.and_then(|entity| focusable.iter().position(|(id, _, _)| *id == entity));
        let target = match nav {
            Some(UiNav::Tab) => current_index.map_or(0, |index| (index + 1) % focusable.len()),
            Some(direction) => neighbor(&focusable, current_index, direction),
            None => current_index.unwrap_or(0),
        };
        let key = focusable[target].1;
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

fn neighbor(
    focusable: &[(EntityId, xgc_base::EntityKey, [f32; 2])],
    current: Option<usize>,
    nav: UiNav,
) -> usize {
    let Some(current) = current else {
        return 0;
    };
    let from = focusable[current].2;
    let mut best: Option<(f32, EntityId, usize)> = None;
    for (index, (entity, _, center)) in focusable.iter().enumerate() {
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

/// 命中测试：可见、可交互、点在矩形与裁剪区内的最上层（EntityId 最大）元素。
pub fn hit_test(world: &World, point: [f32; 2]) -> Option<EntityKey> {
    let mut best: Option<(EntityId, EntityKey)> = None;
    world.for_each2::<UiElement, UiLayout>(|key, element, layout| {
        if !element.interactable
            || !layout.visible
            || !hit_rect(layout.rect, point)
            || !hit_rect(layout.clip, point)
        {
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

fn hit_rect(rect: [f32; 4], point: [f32; 2]) -> bool {
    rect[2] > 0.0 && rect[3] > 0.0 && contains(rect, point)
}

fn contains(rect: [f32; 4], point: [f32; 2]) -> bool {
    point[0] >= rect[0]
        && point[1] >= rect[1]
        && point[0] <= rect[0] + rect[2]
        && point[1] <= rect[1] + rect[3]
}
