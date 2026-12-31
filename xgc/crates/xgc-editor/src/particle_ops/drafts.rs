//! 草稿属于编辑场景中的被检查对象。保留其他对象的未完成输入，不把它送进试玩世界。
use crate::{authoring::SceneToken, EditorState};
use std::collections::HashMap;
use xgc_base::EntityId;
use xgc_world::{ParticleConfig, ParticleEmitter};

pub(crate) struct Draft {
    pub(crate) source: String,
    pub(crate) text: String,
}

#[derive(Default)]
pub(crate) struct Drafts {
    scene: Option<SceneToken>,
    edits: HashMap<EntityId, Draft>,
}

fn target(state: &EditorState) -> Option<(EntityId, &str)> {
    if state.is_playing() {
        return None;
    }
    let entity = state.inspected()?;
    let world = state.world();
    let emitter = world.get::<ParticleEmitter>(world.key(entity)?)?;
    Some((entity, &emitter.config))
}

impl Drafts {
    pub(crate) fn current(&self, state: &EditorState) -> Option<&Draft> {
        self.scene.as_ref()?.check(state).ok()?;
        self.edits.get(&target(state)?.0)
    }

    pub(crate) fn edit(&mut self, state: &EditorState, text: String) {
        let Some((entity, source)) = target(state) else {
            return;
        };
        if self.scene.as_ref().is_none_or(|s| s.check(state).is_err()) {
            self.edits.clear();
            self.scene = Some(state.scene_context.clone());
        }
        if text == source {
            self.edits.remove(&entity);
        } else {
            self.edits
                .entry(entity)
                .or_insert_with(|| Draft {
                    source: source.to_owned(),
                    text: String::new(),
                })
                .text = text;
        }
    }

    pub(crate) fn cancel(&mut self, state: &EditorState) {
        if let Some((entity, _)) = target(state) {
            self.edits.remove(&entity);
        }
    }

    /// 返回现有反射字段命令所需的原文，绝不以解析后的默认值重写未知字段。
    pub(crate) fn take_valid(&mut self, state: &EditorState) -> Option<String> {
        let (entity, source) = target(state)?;
        let draft = self.current(state)?;
        if draft.source != source || ParticleConfig::parse_for_edit(&draft.text).is_err() {
            return None;
        }
        self.edits.remove(&entity).map(|draft| draft.text)
    }
}
