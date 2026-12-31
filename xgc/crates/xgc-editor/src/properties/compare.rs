//! 对照只读编辑草稿和暂停世界，不跨试玩轮次或切场认领同号对象。
use super::{components::Target, ComponentRow, EditorState, Value};
use std::collections::BTreeMap;
use xgc_reflect::FieldPath;

#[cfg(test)]
mod tests;

pub(crate) struct Comparison {
    target: Target,
    pub(crate) query: String,
    pub(crate) changed_only: bool,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum Origin {
    Edit,
    Created,
    OtherScene,
}

pub(crate) struct Snapshot<'a> {
    pub(crate) origin: Origin,
    pub(crate) step: u64,
    edit: Vec<ComponentRow>,
    live: &'a [ComponentRow],
}

type Rows<'a> = BTreeMap<(u32, String), [Option<&'a Value>; 2]>;

fn leaves<'a>(rows: &mut Rows<'a>, side: usize, component: u32, path: String, v: &'a Value) {
    let mut add = |segment: String, child: &'a Value| {
        leaves(rows, side, component, format!("{path}{segment}"), child)
    };
    match v {
        Value::List(items) if !items.is_empty() => {
            for (index, value) in items.iter().enumerate() {
                add(format!("[{index}]"), value);
            }
        }
        Value::Struct(items) | Value::Map(items) if !items.is_empty() => {
            for (name, value) in items {
                let key = if matches!(v, Value::Map(_)) {
                    FieldPath::key_segment(name)
                } else {
                    format!(".{name}")
                };
                add(key, value);
            }
        }
        Value::Enum { variant, payload } => add(format!(".{variant}"), payload),
        _ => rows.entry((component, path)).or_default()[side] = Some(v),
    }
}

fn collect<'a>(edit: &'a [ComponentRow], play: &'a [ComponentRow]) -> Rows<'a> {
    let mut rows = BTreeMap::new();
    for (side, source) in [edit, play].into_iter().enumerate() {
        for c in source {
            for field in &c.fields {
                leaves(
                    &mut rows,
                    side,
                    c.id,
                    format!("{}.{}", c.name, field.schema.name),
                    &field.value,
                );
            }
        }
    }
    rows
}

impl Comparison {
    pub(crate) fn open(state: &EditorState) -> Option<Self> {
        let target = Target::capture(state, state.inspected()?);
        (state.is_paused() && target.current(state)).then_some(Self {
            target,
            query: String::new(),
            changed_only: true,
        })
    }

    pub(crate) fn active(&self, state: &EditorState) -> bool {
        state.is_paused() && self.target.current(state)
    }

    pub(crate) fn snapshot<'a>(
        &self,
        state: &EditorState,
        live: &'a [ComponentRow],
    ) -> Option<Snapshot<'a>> {
        if !self.active(state) {
            return None;
        }
        let entity = self.target.entity;
        let origin = if state.play_scene_generation()? != 0 {
            Origin::OtherScene
        } else if state.world.key(entity).is_none() {
            Origin::Created
        } else {
            Origin::Edit
        };
        Some(Snapshot {
            origin,
            step: state.play_log.step,
            edit: if origin == Origin::Edit {
                state.inspector_rows(&state.world, entity)
            } else {
                Vec::new()
            },
            live,
        })
    }

    pub(crate) fn visible<'a>(
        &self,
        rows: Rows<'a>,
        origin: Origin,
    ) -> impl Iterator<Item = ((u32, String), [Option<&'a Value>; 2])> {
        let query = self.query.trim().to_lowercase();
        let changed_only = self.changed_only && origin == Origin::Edit;
        rows.into_iter().filter(move |((_, path), [before, now])| {
            (!changed_only || before != now)
                && (query.is_empty() || path.to_lowercase().contains(&query))
        })
    }
}

impl Snapshot<'_> {
    pub(crate) fn rows(&self) -> Rows<'_> {
        collect(&self.edit, self.live)
    }
}

/// 空字符串展示为引号，复制时应保留它的原文。
pub(crate) fn copy_value(value: &Value) -> String {
    match value {
        Value::String(raw) => raw.clone(),
        _ => super::describe(value),
    }
}
