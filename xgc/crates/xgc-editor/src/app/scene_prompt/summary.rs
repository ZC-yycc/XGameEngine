//! 按原始文件的实体身份核对作者修改。仅在发起离开决定时生成，试玩只看进入 Play 前的世界。
use super::{display_path, theme::*, EditorState};
use crate::app::project::Location;
use eframe::egui::{self, Ui};
use std::collections::BTreeMap;
use xgc_reflect::Component;
use xgc_world::{ComponentData, GlobalTransform, Parent, Transform, World};

#[derive(Default)]
pub(super) struct Summary {
    added: usize,
    changed: usize,
    removed: usize,
    environment: bool,
    available: bool,
}

impl Summary {
    pub(super) fn collect(state: &EditorState) -> Self {
        let Some(file) = &state.file else {
            return Self {
                added: state.world.world_data().entities.len(),
                ..Default::default()
            };
        };
        let Ok(saved) = xgc_store::decode_world_json(&file.bytes) else {
            return Self::default();
        };
        // 老场景中省略的字段会由正式加载流程补齐。原文与内存值直接比较会把这些默认值算成作者修改。
        let mut base = state.project.as_ref().map_or_else(World::new, |session| {
            session.project_components().create_world()
        });
        if base.restore_world_data(&saved).is_err() {
            return Self::default();
        }
        xgc_sim::HierarchySystem::refresh_scene_globals(&mut base);
        let saved = base.world_data();
        let draft = state.world.world_data();
        let mut summary = Self {
            available: true,
            environment: saved.environment != draft.environment,
            ..Default::default()
        };
        // 父节点移动时会重算子树的全局矩阵。只比较直接编辑的组件，忽略行版本和排列顺序。
        let components = |mut data: Vec<ComponentData>| {
            let derived = data
                .iter()
                .any(|c| matches!(c.component, Transform::ID | Parent::ID));
            data.sort_unstable_by_key(|c| c.component);
            for component in &mut data {
                if derived && component.component == GlobalTransform::ID {
                    component.fields.clear();
                }
                component.fields.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            }
            data
        };
        let mut before: BTreeMap<_, _> = saved
            .entities
            .into_iter()
            .map(|e| (e.id, e.components))
            .collect();
        for entity in draft.entities {
            if let Some(old) = before.remove(&entity.id) {
                if components(old) != components(entity.components) {
                    summary.changed += 1;
                }
            } else {
                summary.added += 1;
            }
        }
        summary.removed = before.len();
        summary
    }

    pub(super) fn show(&self, ui: &mut Ui, state: &EditorState, location: Option<&Location>) {
        if let (Some(loc), Some(name)) = (location, state.project_name()) {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(MUTED, loc.kind);
                ui.strong(name);
            });
            ui.add(egui::Label::new(&loc.path).wrap().selectable(true));
        }
        if let Some(path) = state.path() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(MUTED, "Current scene");
                if let Some(scene) = state.current_scene() {
                    ui.strong(scene);
                } else {
                    ui.strong(display_path(path));
                }
            });
        } else {
            ui.strong("Untitled scene");
            ui.label(format!("Objects  {}", self.added));
        }
        if self.available {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(MUTED, "Objects");
                ui.label(format!("Added  {}", self.added));
                ui.label(format!("Changed  {}", self.changed));
                ui.label(format!("Removed  {}", self.removed));
                if self.environment {
                    ui.colored_label(GOLD, "Environment changed");
                }
            });
        }
    }
}
