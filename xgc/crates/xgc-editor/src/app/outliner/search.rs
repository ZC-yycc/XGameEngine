//! 普通树和临时搜索共用一棵深度优先树。命中列表只存实际命中的行号。
use super::{egui, EntityId, Name, Tree, World};
use crate::EditorState;
use xgc_base::EntityKey;
use xgc_reflect::ComponentId;

#[derive(Default)]
pub(super) struct Search {
    pub origin: Option<EntityId>,
    pub hits: Vec<usize>,
    query: String,
    pub revision: Option<u64>,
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

impl Tree {
    pub(super) fn search(&mut self, state: &EditorState, query: &str) -> bool {
        let world = state.world();
        let search = self.search.get_or_insert_with(|| Search {
            origin: state.selected(),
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
        search.query = query.to_owned();
        search.revision = Some(world.revision());
        search.names.clear();
        search.names.extend(world.archetype_versions::<Name>());
        let terms: Vec<_> = query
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

    pub(super) fn clear_search(&mut self, state: &mut EditorState) {
        if let Some(search) = self.search.take() {
            state.select(search.origin.filter(|id| state.world().key(*id).is_some()));
            self.visits.clear();
        }
    }

    pub(super) fn next_hit(&self, selected: Option<EntityId>, forward: bool) -> Option<EntityId> {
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

    pub(super) fn enter_target(&self, selected: Option<EntityId>) -> Option<EntityId> {
        let hits = &self.search.as_ref()?.hits;
        match hits.as_slice() {
            [i] => Some(self.rows[*i].0),
            _ => selected.filter(|id| hits.iter().any(|&i| self.rows[i].0 == *id)),
        }
    }
}

pub(super) fn filter_menu(
    ui: &mut egui::Ui,
    state: &EditorState,
    query: &mut String,
    hide_id: &mut bool,
    flags: &mut crate::scene_view::flags::SceneFlags,
) -> bool {
    let mut open = false;
    ui.menu_button("Filter", |ui| {
        open = true;
        let mut show_id = !*hide_id;
        if ui.checkbox(&mut show_id, "Show IDs").changed() {
            *hide_id = !show_id;
        }
        flags.reset_menu(ui);
        ui.separator();
        let active: Vec<_> = query.split_whitespace().collect();
        let mut types = state.component_registry().schema().types;
        types.retain(|ty| {
            state.world().count_component(ComponentId(ty.id)) > 0
                || active
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(&format!("t:{}", ty.name)))
        });
        // 实例筛选沿用组件条件，菜单开关和手输查询只有一份状态。
        let prefab = <super::PrefabInstance as xgc_reflect::Component>::NAME;
        types
            .sort_unstable_by(|a, b| (a.name != prefab, &a.name).cmp(&(b.name != prefab, &b.name)));
        let mut next = None;
        super::scroll_style(ui);
        // 菜单初次展开时完整显示十行，避免底部只出现半个组件名。
        let row_height = 24.;
        let gap = ui.spacing().item_spacing.y;
        egui::ScrollArea::vertical()
            .max_height((row_height + gap) * 10. - gap)
            .show(ui, |ui| {
                ui.set_width(210.);
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                ui.spacing_mut().interact_size.y = row_height;
                if types.is_empty() {
                    ui.label("No components in this scene");
                }
                for ty in types {
                    let name = ty.name;
                    let token = format!("t:{name}");
                    let checked = active.iter().any(|s| s.eq_ignore_ascii_case(&token));
                    if ui
                        .with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                            let label = if name == prefab {
                                "Instances only"
                            } else {
                                &name
                            };
                            ui.selectable_label(checked, label).on_hover_text(&token)
                        })
                        .inner
                        .clicked()
                    {
                        let mut terms: Vec<_> = active
                            .iter()
                            .copied()
                            .filter(|s| !s.eq_ignore_ascii_case(&token))
                            .collect();
                        if !checked {
                            terms.push(&token);
                        }
                        next = Some(terms.join(" "));
                        ui.close_menu();
                    }
                }
            });
        if let Some(text) = next {
            *query = text;
            open = false;
        }
    });
    open
}
