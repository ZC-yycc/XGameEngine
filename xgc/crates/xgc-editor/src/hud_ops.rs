//! 画布只在编辑器侧预览。布局与交互复用游戏世界，文本使用工程实际提供的译文。
use crate::EditorState;
use std::sync::Arc;
use xgc_asset::localization::{GameText, TextCatalog};
use xgc_base::EntityId;
use xgc_host::Language;
use xgc_world::{UiElement, UiLayout, UiLayoutTree, World};

mod drag;
mod probe;
pub(crate) use drag::{Drag, Handle, View};
pub(crate) use probe::Probe;

#[cfg(test)]
pub(crate) mod tests;

/// 撤销或重开可能重用同一编号与修订号，必须连同编辑上下文一起核对。
struct Source {
    context: Arc<()>,
    revision: u64,
}

impl Source {
    fn preview(state: &EditorState) -> Result<(Self, World), String> {
        let source = state.world();
        let mut preview = source.empty_with_same_components();
        // 实体快照不含场景环境。拖动和试按必须使用同一份实际灯光。
        preview.restore_snapshot(&source.snapshot())?;
        preview.set_environment(source.environment().clone());
        let origin = Self {
            context: state.edit_context.clone(),
            revision: source.revision(),
        };
        Ok((origin, preview))
    }

    fn current(&self, state: &EditorState) -> bool {
        !state.is_playing()
            && Arc::ptr_eq(&self.context, &state.edit_context)
            && self.revision == state.world().revision()
    }
}

pub(crate) fn element(world: &World, id: EntityId) -> Option<&UiElement> {
    let key = world.key(id)?;
    world.has::<UiLayout>(key).then(|| world.get(key))?
}

pub(crate) fn load_text(state: &EditorState, language: Language) -> Result<GameText, String> {
    if state.asset_root().is_none() {
        return Ok(GameText {
            language,
            ..Default::default()
        });
    }
    Ok(GameText {
        language,
        catalog: TextCatalog::load(&state.asset_paths())?,
        bindings: state
            .authored_input_map()?
            .as_ref()
            .map(xgc_host::binding_labels)
            .unwrap_or_default(),
    })
}

// 只显示项目提供的译文。单语工程也要正确标出预览的实际语言。
pub(crate) fn preview_languages(text: &mut GameText) -> Vec<Language> {
    let languages: Vec<_> = Language::ALL
        .into_iter()
        .filter(|lang| {
            text.catalog
                .translations()
                .any(|(_, code, _)| code == lang.code())
        })
        .collect();
    if !languages.contains(&text.language) {
        if let Some(first) = languages.first() {
            text.language = *first;
        }
    }
    languages
}

#[test]
fn preview_uses_an_authored_language_even_without_an_english_entry() {
    let mut text = GameText {
        language: Language::English,
        catalog: TextCatalog::parse(r#"{"city":{"ja":"東京"}}"#.as_bytes()).unwrap(),
        ..Default::default()
    };
    assert_eq!(preview_languages(&mut text), [Language::Japanese]);
    assert_eq!(text.language, Language::Japanese);
    assert_eq!(text.display("loc://city").unwrap(), "東京");
}

pub(crate) fn hit(tree: &UiLayoutTree, world: &World, point: [f32; 2]) -> Option<EntityId> {
    let inside = |r: [f32; 4]| {
        (0..2).all(|i| r[i + 2] > 0. && point[i] >= r[i] && point[i] <= r[i] + r[i + 2])
    };
    // 只考虑有布局的对象，重叠时采用最后绘制的有效目标。
    tree.resolved()
        .filter(|(k, l)| world.has::<UiLayout>(*k) && l.visible && inside(l.rect) && inside(l.clip))
        .filter_map(|(k, _)| world.entity(k))
        .last()
}

pub(crate) fn geometry_issue(layout: UiLayout, size: [u32; 2]) -> Option<&'static str> {
    let r = layout.rect;
    let within = |region: [f32; 4]| {
        (0..2).all(|i| r[i] >= region[i] && r[i] + r[i + 2] <= region[i] + region[i + 2])
    };
    if !layout.visible {
        Some("Hidden")
    } else if r[2] <= 0. || r[3] <= 0. || !r.into_iter().all(f32::is_finite) {
        Some("Invalid size")
    } else if !within([0., 0., size[0] as f32, size[1] as f32]) {
        Some("Outside canvas")
    } else if !within(layout.clip) {
        Some("Clipped by parent")
    } else {
        None
    }
}
