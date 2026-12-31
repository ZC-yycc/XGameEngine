//! 变换手势的起点、试算和一次性提交。取消直接丢弃预览，不操作历史。
use super::snap;
use crate::EditorState;
use std::sync::Arc;
use xgc_base::EntityId;
use xgc_world::{plan_transform, GlobalTransform, Transform, TransformIntent, World};

type Triple = [f32; 3];
const BASIS: [Triple; 3] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GizmoMode {
    Translate,
    Rotate,
    Scale,
}

#[derive(Clone, Copy)]
pub(crate) struct Gizmo {
    pub center: Triple,
    pub axes: [Triple; 3],
    pub length: f32,
    pub mode: GizmoMode,
    pub local: bool,
}

impl Gizmo {
    pub(crate) fn new(
        mode: GizmoMode,
        local: bool,
        start: GlobalTransform,
        center: Triple,
        length: f32,
    ) -> Self {
        let local = local || mode == GizmoMode::Scale;
        let axes = if local {
            let rotation = GlobalTransform {
                rotation: start.rotation,
                ..Default::default()
            };
            BASIS.map(|axis| GlobalTransform::compose_position(&rotation, axis))
        } else {
            BASIS
        };
        Self {
            center,
            axes,
            length,
            mode,
            local,
        }
    }
}

pub(crate) struct TransformDrag {
    world: World,
    context: Arc<()>,
    revision: u64,
    entity: EntityId,
    start: GlobalTransform,
    original: Transform,
    shape: Gizmo,
    axis: Option<usize>,
    amount: f32,
    applied: f32,
}

impl TransformDrag {
    pub(crate) fn begin(
        state: &EditorState,
        entity: EntityId,
        shape: Gizmo,
        axis: Option<usize>,
    ) -> Result<Self, String> {
        if state.is_playing() || state.selected() != Some(entity) {
            return Err("Select an editable object before dragging".into());
        }
        if axis.is_some_and(|index| index >= 3)
            || (axis.is_none() && shape.mode != GizmoMode::Scale)
        {
            return Err("Invalid transform axis".into());
        }
        let source = state.world();
        let key = source.key(entity).ok_or("The object no longer exists")?;
        let original = *source
            .get::<Transform>(key)
            .ok_or("The object has no transform")?;
        let start = source
            .get::<GlobalTransform>(key)
            .copied()
            .unwrap_or_else(|| GlobalTransform::from_local(&original));
        let mut world = source.empty_with_same_components();
        world
            .restore_world_data(&source.world_data())
            .map_err(|_| "Cannot prepare a transform preview")?;
        Ok(Self {
            world,
            context: state.edit_context.clone(),
            revision: source.revision(),
            entity,
            start,
            original,
            shape,
            axis,
            amount: 0.,
            applied: 0.,
        })
    }

    pub(crate) fn shape(&self) -> Gizmo {
        self.shape
    }

    pub(crate) fn applied(&self) -> f32 {
        self.applied
    }

    pub(crate) fn world(&self) -> &World {
        &self.world
    }

    pub(crate) fn current(&self, state: &EditorState) -> bool {
        Arc::ptr_eq(&self.context, &state.edit_context)
            && !state.is_playing()
            && state.selected() == Some(self.entity)
            && state.world().revision() == self.revision
    }

    fn target(&self, amount: f32, step: Option<f32>) -> f32 {
        let quantize = |value| step.map_or(value, |step| snap(value, step));
        match self.shape.mode {
            GizmoMode::Translate if !self.shape.local => {
                let base = self.shape.center[self.axis.unwrap()];
                if amount.abs() < 1e-6 {
                    0.
                } else {
                    quantize(base + amount) - base
                }
            }
            GizmoMode::Translate | GizmoMode::Rotate => quantize(amount),
            GizmoMode::Scale => (1. + quantize(amount)).max(0.01) - 1.,
        }
    }

    fn intent(&self, value: f32) -> TransformIntent {
        let intent = TransformIntent::new(self.entity);
        if value == 0. {
            return intent
                .local_position(self.original.position)
                .rotation(self.original.rotation)
                .scale(self.original.scale);
        }
        let offset: Triple = std::array::from_fn(|i| self.start.position[i] - self.shape.center[i]);
        let axis = self.axis.map(|a| self.shape.axes[a]);
        let shifted = |intent: TransformIntent, d: Triple| {
            if self.shape.center == self.start.position {
                intent
            } else {
                intent.position(std::array::from_fn(|i| self.shape.center[i] + d[i]))
            }
        };
        match self.shape.mode {
            GizmoMode::Translate => {
                let axis = axis.unwrap();
                intent.position(std::array::from_fn(|i| {
                    self.start.position[i] + axis[i] * value
                }))
            }
            GizmoMode::Scale => {
                let mut scale = self.original.scale;
                let delta = if let Some(k) = self.axis {
                    scale[k] *= 1. + value;
                    let dir = self.shape.axes[k];
                    let along = (0..3).map(|j| dir[j] * offset[j]).sum::<f32>();
                    std::array::from_fn(|j| offset[j] + dir[j] * along * value)
                } else {
                    scale = scale.map(|s| s * (1. + value));
                    offset.map(|d| d * (1. + value))
                };
                shifted(intent.scale(scale), delta)
            }
            GizmoMode::Rotate => {
                let axis = axis.unwrap();
                let (s, c) = (value.to_radians() * 0.5).sin_cos();
                let rotation = [axis[0] * s, axis[1] * s, axis[2] * s, c];
                let rotated = GlobalTransform::compose_position(
                    &GlobalTransform {
                        rotation,
                        ..Default::default()
                    },
                    offset,
                );
                shifted(intent.rotate(axis, value - self.applied), rotated)
            }
        }
    }

    /// 输入层只传轴向增量。先累计再吸附，不能把连续的小步舍入掉。
    pub(crate) fn update(&mut self, delta: f32, step: Option<f32>) -> Result<(), String> {
        let amount = self.amount + delta;
        let value = self.target(amount, step);
        if !amount.is_finite() || !value.is_finite() {
            return Err("Invalid transform distance".into());
        }
        if value == self.applied {
            self.amount = amount;
            return Ok(());
        }
        let commands = plan_transform(&self.world, &self.intent(value))
            .map_err(|_| "Cannot transform this object. Check its parent and scale.")?;
        if !commands.is_empty() {
            let plan = self.world.plan(commands);
            self.world
                .apply(&plan)
                .map_err(|_| "Transform preview failed")?;
        }
        self.amount = amount;
        self.applied = value;
        Ok(())
    }

    pub(crate) fn commit(self, state: &mut EditorState) -> Result<(), String> {
        if !self.current(state) {
            return Err("Transform canceled".into());
        }
        if self.applied == 0. {
            return Ok(());
        }
        let local = self
            .world
            .key(self.entity)
            .and_then(|k| self.world.get::<Transform>(k))
            .ok_or("The object has no transform")?;
        // 固化预览里的局部姿态，父链和后代仍由唯一的变换计划计算。多帧也只写一条历史。
        let intent = TransformIntent::new(self.entity)
            .local_position(local.position)
            .rotation(local.rotation)
            .scale(local.scale);
        let changes =
            plan_transform(state.world(), &intent).map_err(|_| "Cannot apply the transform")?;
        if !changes.is_empty() {
            let plan = state.world().plan(changes);
            state
                .apply_edit_plan(&plan)
                .map_err(|_| "Cannot apply the transform")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
