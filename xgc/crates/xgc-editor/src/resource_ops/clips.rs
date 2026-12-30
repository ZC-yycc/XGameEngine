//! 已有文件、录制与解除绑定都按同一份变换剪辑契约修改 Animator。
use crate::EditorState;
use xgc_base::{EntityId, EntityKey};
use xgc_world::{AnimationState, Animator, Command, Component, Transform};

pub(crate) fn compatible(state: &EditorState, key: EntityKey, a: &Animator) -> bool {
    let world = state.world();
    world.has::<Transform>(key)
        && !world.has::<AnimationState>(key)
        && a.clip.is_empty()
        && a.root_motion.is_empty()
        && a.blend_duration <= 0.
}

pub(crate) fn commands(
    state: &EditorState,
    entity: EntityId,
    clip: Option<(&str, f32)>,
) -> Result<Vec<Command>, String> {
    let world = state.world();
    let key = world.key(entity).ok_or("Object no longer exists.")?;
    let original = world
        .get::<Animator>(key)
        .ok_or_else(|| format!("Missing Animator on #{entity}"))?;
    let mut next = original.clone();
    let mut fields = vec!["transform_clip", "time", "duration"];
    next.time = 0.;
    if let Some((path, duration)) = clip {
        if !compatible(state, key, original) {
            return Err(format!("#{entity} needs a Transform and an Animator without a model clip, blend, root motion or state machine."));
        }
        // 录制的是局部绝对姿态，不能沿用已有模型的基准值。
        next.transform_clip = path.into();
        next.duration = duration;
        next.base_position = [0.; 3];
        next.base_rotation = [0., 0., 0., 1.];
        next.base_scale = [1.; 3];
        fields.extend(["base_position", "base_rotation", "base_scale"]);
    } else {
        // 损坏或不再兼容的引用仍允许清除。
        next.transform_clip.clear();
        next.duration = 0.;
    }
    Ok(fields
        .into_iter()
        .filter(|field| next.get_field(field) != original.get_field(field))
        .map(|field| Command::SetField {
            entity,
            component: Animator::ID,
            field: field.into(),
            value: next.get_field(field).expect("内建动画字段"),
        })
        .collect())
}

pub(crate) fn detach(state: &mut EditorState, entity: EntityId) -> Result<(), String> {
    let changes = commands(state, entity, None)?;
    if changes.is_empty() {
        return Ok(());
    }
    state.apply_edit_plan(&state.world().plan(changes))
}

/// 绑定时的检查也要覆盖反方向操作，例如先绑定再移除 Transform。
/// 只检查可能引入冲突的目标，允许旧场景先清掉损坏的引用。
pub(crate) fn check_plan(world: &xgc_world::World, plan: &xgc_world::Plan) -> Result<(), String> {
    use std::collections::BTreeSet;
    use xgc_world::Value;
    let has_text = |value: &Value| value.as_string().is_some_and(|s| !s.is_empty());
    let mut targets = BTreeSet::new();
    for command in &plan.commands {
        match command {
            Command::SetField {
                entity,
                component,
                field,
                value,
            } if *component == Animator::ID
                && matches!(field.as_str(), "clip" | "root_motion" | "transform_clip")
                && has_text(value) =>
            {
                targets.insert(*entity);
            }
            Command::AddComponent { entity, component }
                if matches!(component.component, AnimationState::ID | Animator::ID) =>
            {
                targets.insert(*entity);
            }
            Command::RemoveComponent { entity, component } if *component == Transform::ID => {
                targets.insert(*entity);
            }
            Command::Spawn { data } | Command::Replace { data }
                if data.components.iter().any(|c| {
                    c.component == Animator::ID
                        && c.fields
                            .iter()
                            .any(|(k, v)| k == "transform_clip" && has_text(v))
                }) =>
            {
                targets.insert(data.id);
            }
            _ => {}
        }
    }
    if targets.is_empty() {
        return Ok(());
    }
    let rows = world
        .preview_entities(&plan.commands)
        .map_err(|_| "Cannot verify the animation changes.")?;
    for row in rows {
        let active = |field| row.get(Animator::ID, field).as_ref().is_some_and(has_text);
        if !targets.contains(&row.id()) || !active("transform_clip") {
            continue;
        }
        let ids = row.component_ids();
        if !ids.contains(&Transform::ID)
            || ids.contains(&AnimationState::ID)
            || active("clip")
            || active("root_motion")
        {
            return Err(format!("Clear Transform Clip on #{} first. This binding requires a local Transform without a model clip, root motion or state machine.", row.id()));
        }
    }
    Ok(())
}
