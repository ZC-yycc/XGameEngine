//! 从 UI 元素和父链求出指定视口中的矩形、裁剪和可见性。

use std::collections::HashMap;

use xgc_base::{EntityId, EntityKey};

use crate::{Parent, UiElement, UiLayout, World};

/// 最近一次求解的 UI 布局。模拟和绘制可分别持有实例，并跨帧复用容量。
#[derive(Default)]
pub struct UiLayoutTree {
    nodes: Vec<Node>,
    indices: HashMap<EntityId, usize>,
}

struct Node {
    id: EntityId,
    key: EntityKey,
    anchor_min: [f32; 2],
    anchor_max: [f32; 2],
    offset_min: [f32; 2],
    offset_max: [f32; 2],
    visible: bool,
    clip_children: bool,
    parent_rect: [f32; 4],
    state: LayoutState,
}

#[derive(Clone, Copy)]
enum LayoutState {
    Pending,
    Visiting,
    Resolved(UiLayout),
}

impl Node {
    fn layout(&self) -> Option<UiLayout> {
        match self.state {
            LayoutState::Resolved(layout) => Some(layout),
            _ => None,
        }
    }
}

impl UiLayoutTree {
    /// 每次从当前世界重建。只带 `UiElement` 的祖先也为后代提供布局和裁剪。
    pub fn resolve(&mut self, world: &World, viewport: [f32; 2]) {
        self.nodes.clear();
        self.indices.clear();
        world.for_each::<UiElement>(|key, element| {
            if let Some(id) = world.entity(key) {
                self.nodes.push(Node {
                    id,
                    key,
                    anchor_min: element.anchor_min,
                    anchor_max: element.anchor_max,
                    offset_min: element.offset_min,
                    offset_max: element.offset_max,
                    visible: element.visible,
                    clip_children: element.clip_children,
                    parent_rect: [0.; 4],
                    state: LayoutState::Pending,
                });
            }
        });
        // ID 唯一，按此顺序开始求解才能固定环的回退位置和最终的写回顺序。
        self.nodes.sort_unstable_by_key(|node| node.id);
        self.indices.extend(
            self.nodes
                .iter()
                .enumerate()
                .map(|(index, node)| (node.id, index)),
        );
        let rect = [0.0, 0.0, viewport[0], viewport[1]];
        let viewport = UiLayout {
            rect,
            clip: rect,
            visible: true,
        };
        for index in 0..self.nodes.len() {
            self.resolve_node(world, index, viewport);
        }
    }

    /// 按持久实体 ID 递增返回本次求解的全部布局。
    pub fn resolved(&self) -> impl Iterator<Item = (EntityKey, UiLayout)> + '_ {
        self.nodes
            .iter()
            .filter_map(|node| Some((node.key, node.layout()?)))
    }

    /// 按持久实体 ID 查询本次求解的布局。
    pub fn get(&self, id: EntityId) -> Option<UiLayout> {
        self.nodes[*self.indices.get(&id)?].layout()
    }

    /// 锚点所在的参考矩形。保留本次实际使用的父框，跨过普通父实体和环路回退时也不会分歧。
    pub fn parent_rect(&self, id: EntityId) -> Option<[f32; 4]> {
        Some(self.nodes[*self.indices.get(&id)?].parent_rect)
    }

    fn resolve_node(
        &mut self,
        world: &World,
        index: usize,
        viewport: UiLayout,
    ) -> (UiLayout, bool) {
        let node = &mut self.nodes[index];
        match node.state {
            LayoutState::Resolved(layout) => return (layout, node.clip_children),
            LayoutState::Visiting => return (viewport, node.clip_children),
            LayoutState::Pending => node.state = LayoutState::Visiting,
        }
        let parent = nearest_ui_parent(world, node.key, &self.indices);
        let (parent, clip_children) = parent
            .map(|index| self.resolve_node(world, index, viewport))
            .unwrap_or((viewport, false));
        let parent_rect = parent.rect;
        let clip = if clip_children {
            intersect(parent.clip, parent_rect)
        } else {
            parent.clip
        };
        let input = &mut self.nodes[index];
        input.parent_rect = parent_rect;
        let rect = [
            parent_rect[0] + input.anchor_min[0] * parent_rect[2] + input.offset_min[0],
            parent_rect[1] + input.anchor_min[1] * parent_rect[3] + input.offset_min[1],
            (input.anchor_max[0] - input.anchor_min[0]) * parent_rect[2] + input.offset_max[0]
                - input.offset_min[0],
            (input.anchor_max[1] - input.anchor_min[1]) * parent_rect[3] + input.offset_max[1]
                - input.offset_min[1],
        ];
        let layout = UiLayout {
            rect,
            clip,
            visible: input.visible && parent.visible,
        };
        input.state = LayoutState::Resolved(layout);
        (layout, input.clip_children)
    }
}

fn nearest_ui_parent(
    world: &World,
    mut key: EntityKey,
    indices: &HashMap<EntityId, usize>,
) -> Option<usize> {
    // 普通实体可以隔在两层 UI 之间，普通父链成环时在实体数内收口。
    for _ in 0..world.len() {
        let parent = world.get::<Parent>(key)?.entity;
        if let Some(&index) = indices.get(&parent) {
            return Some(index);
        }
        key = world.key(parent)?;
    }
    None
}

fn intersect(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let x = a[0].max(b[0]);
    let y = a[1].max(b[1]);
    let right = (a[0] + a[2]).min(b[0] + b[2]);
    let bottom = (a[1] + a[3]).min(b[1] + b[3]);
    [x, y, (right - x).max(0.0), (bottom - y).max(0.0)]
}
