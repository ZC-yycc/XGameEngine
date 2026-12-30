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
