//! 普通树和临时搜索共用一棵深度优先树。命中列表只存实际命中的行号。
use crate::EditorState;
use std::collections::HashSet;
use xgc_base::{EntityId, EntityKey};
use xgc_reflect::ComponentId;
use xgc_world::{Name, Parent, World};

#[derive(Default)]
struct Search {
    origin: Vec<EntityId>,
    hits: Vec<usize>,
    query: String,
    revision: Option<u64>,
    names: Vec<u64>,
}

enum Term<'a> {
    Id(Option<u64>),
    Name(&'a str),
    Type(Vec<ComponentId>),
}

impl<'a> Term<'a> {
    fn parse(state: &EditorState, token: &'a str) -> Self {
        if let Some(id) = token.strip_prefix('#') {
            return Self::Id(id.parse().ok());
        }
        if let Some(kind) = token.strip_prefix("t:") {
            let registry = state.component_registry();
            // 菜单写入完整的注册名，不能顺带选中名称相似的插件组件。
            if let Some(ty) = registry.by_name(kind) {
                return Self::Type(vec![ComponentId(ty.id)]);
            }
            let types = registry
                .schema()
                .types
                .into_iter()
                .filter(|ty| !kind.is_empty() && ty.name.to_lowercase().contains(kind))
                .map(|ty| ComponentId(ty.id))
                .collect();
            return Self::Type(types);
        }
        Self::Name(token)
    }

    fn matches(&self, world: &World, id: EntityId, key: EntityKey) -> bool {
        match self {
            Self::Id(expected) => Some(id.raw()) == *expected,
            Self::Type(types) => types.iter().any(|ty| world.has_component(key, *ty)),
            Self::Name(part) => {
                world
                    .get::<Name>(key)
                    .is_some_and(|n| n.value.to_lowercase().contains(part))
                    || (part.bytes().all(|b| b.is_ascii_digit()) && id.to_string().contains(part))
            }
        }
    }
}

/// 完整树保存分支关系，可见行只保存索引。焦点、搜索和范围选择用同一份行序。
#[derive(Default)]
pub struct Outline {
    pub(crate) rows: Vec<(EntityId, usize, bool)>,
    pub(crate) visible: Vec<usize>,
    collapsed: HashSet<EntityId>,
    search: Option<Search>,
}

impl Outline {
    /// 切走只留折叠与搜索前的选择。行号、命中与名称版本都属于旧世界。
    pub(crate) fn park(&mut self) {
        self.rows = Vec::new();
        self.visible = Vec::new();
        if let Some(search) = &mut self.search {
            *search = Search {
                origin: std::mem::take(&mut search.origin),
                ..Default::default()
            };
        }
    }

    pub fn rebuild(&mut self, world: &World) {
        if let Some(search) = &mut self.search {
            search.revision = None;
            search.hits.clear();
        }
        self.visible.clear();
        super::rebuild(&mut self.rows, world);
    }

    pub fn collapsed(&self, id: EntityId) -> bool {
        self.collapsed.contains(&id)
    }
    pub fn fold(&mut self, id: EntityId) {
        if !self.collapsed.remove(&id) {
            self.collapsed.insert(id);
        }
    }

    pub fn matches(&self) -> Option<usize> {
        self.search.as_ref().map(|s| s.hits.len())
    }
    pub fn context_row(&self, index: usize) -> bool {
        self.search
            .as_ref()
            .is_some_and(|s| s.hits.binary_search(&index).is_err())
    }
    /// 外部定位、拖放或确认命中后保留新选择，不恢复搜索前的选区。
    pub fn leave_search(&mut self) {
        self.search = None;
    }

    pub fn index(&self, id: EntityId) -> Option<usize> {
        self.visible.iter().position(|&i| self.rows[i].0 == id)
    }
    pub fn unfiltered(&mut self, world: &World, reveal: Option<EntityId>) {
        if let Some(mut id) = reveal {
            for _ in 0..self.rows.len() {
                let Some(parent) = world.key(id).and_then(|k| world.get::<Parent>(k)) else {
                    break;
                };
                id = parent.entity;
                self.collapsed.remove(&id);
            }
        }
        self.refresh_visible();
    }

    pub(crate) fn refresh_visible(&mut self) {
        self.visible.clear();
        let mut hidden_below = usize::MAX;
        for (i, &(id, depth, branch)) in self.rows.iter().enumerate() {
            if depth > hidden_below {
                continue;
            }
            hidden_below = if branch && self.collapsed.contains(&id) {
                depth
            } else {
                usize::MAX
            };
            self.visible.push(i);
        }
    }

    pub fn search(&mut self, state: &EditorState, query: &str) -> bool {
        let world = state.world();
        let query = query.trim().to_lowercase();
        let search = self.search.get_or_insert_with(|| Search {
            origin: state.selection(),
            ..Default::default()
        });
        let changed = search.query != query;
        // 直接借出 Name 可写列也能改名，此时世界修订号未必改变。
        if !changed
            && search.revision == Some(world.revision())
            && world
                .archetype_versions::<Name>()
                .eq(search.names.iter().copied())
        {
            return false;
        }
        search.query = query;
        search.revision = Some(world.revision());
        search.names.clear();
        search.names.extend(world.archetype_versions::<Name>());
        let terms: Vec<_> = search
            .query
            .split_whitespace()
            .map(|token| Term::parse(state, token))
            .collect();
        search.hits.clear();
        self.visible.clear();
        // 逆序遇到更浅的行就是尚未收集的祖先。用树的实际深度，不沿异常 Parent 环回溯。
        let mut depth_needed = 0;
        for (index, &(id, depth, _)) in self.rows.iter().enumerate().rev() {
            let hit = world
                .key(id)
                .is_some_and(|key| terms.iter().all(|t| t.matches(world, id, key)));
            if hit {
                search.hits.push(index);
            }
            if hit || depth < depth_needed {
                self.visible.push(index);
                depth_needed = depth;
            }
        }
        self.visible.reverse();
        search.hits.reverse();
        changed
    }

    pub fn clear_search(&mut self, state: &mut EditorState) {
        if let Some(search) = self.search.take() {
            // 搜索只预览选择。原组选项失效时整体放弃，避免删除等命令误作用于剩余对象。
            if search
                .origin
                .iter()
                .all(|id| state.world().key(*id).is_some())
            {
                if state.is_playing() {
                    state.select(search.origin.first().copied());
                } else {
                    state.select_many(search.origin);
                }
            } else {
                state.select(None);
            }
        }
    }

    pub fn next_hit(&self, selected: Option<EntityId>, forward: bool) -> Option<EntityId> {
        let hits = &self.search.as_ref()?.hits;
        let current = hits.iter().position(|&i| Some(self.rows[i].0) == selected);
        let last = hits.len().checked_sub(1)?;
        let index = if forward {
            current.map_or(0, |n| (n + 1).min(last))
        } else {
            current.map_or(last, |n| n.saturating_sub(1))
        };
        Some(self.rows[hits[index]].0)
    }

    pub fn enter_target(&self, selected: Option<EntityId>) -> Option<EntityId> {
        let hits = &self.search.as_ref()?.hits;
        match hits.as_slice() {
            [i] => Some(self.rows[*i].0),
            _ => selected.filter(|id| hits.iter().any(|&i| self.rows[i].0 == *id)),
        }
    }

    pub fn clear_filtered_selection(&self, state: &mut EditorState) {
        if !state.group().is_empty() {
            self.visible_group(state);
        } else if state.selected().is_some_and(|id| self.index(id).is_none()) {
            state.select(None);
        }
    }
    /// Shift 从原锚点沿可见行扩展，Ctrl 与 Shift 同按时保留已有选择。
    pub fn choose(&self, state: &mut EditorState, id: EntityId, toggle: bool, range: bool) {
        if state.world().key(id).is_none() || self.index(id).is_none() {
            return;
        }
        if state.is_playing() || (!toggle && !range) {
            state.select(Some(id));
            return;
        }
        let mut picked = state.selection();
        if range {
            let indices = picked
                .first()
                .and_then(|&a| self.index(a))
                .zip(self.index(id));
            if let Some((start, end)) = indices {
                if !toggle {
                    picked.truncate(1);
                }
                let mut seen = picked.iter().copied().collect::<HashSet<_>>();
                for &row in &self.visible[start.min(end)..=start.max(end)] {
                    let member = self.rows[row].0;
                    if seen.insert(member) {
                        picked.push(member);
                    }
                }
            } else {
                picked = vec![id];
            }
        } else if picked.contains(&id) {
            picked.retain(|&member| member != id);
        } else {
            picked.push(id);
        }
        state.select_many(picked);
    }

    /// 筛选会遮住部分选择。清空整组，不能让后续命令绕过当前可见范围。
    pub fn visible_group(&self, state: &mut EditorState) -> HashSet<EntityId> {
        let group = state.group();
        if group.is_empty() {
            return HashSet::new();
        }
        let selected = group.iter().copied().collect::<HashSet<_>>();
        let remaining = self
            .visible
            .iter()
            .filter(|&&i| selected.contains(&self.rows[i].0))
            .count();
        if remaining != selected.len() {
            state.select(None);
            return HashSet::new();
        }
        selected
    }
}
