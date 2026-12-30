//! 整组位移和绕中心变换只改选中分支的最外层根。与手柄共用世界转局部和父先子后传播。
use super::{
    axis_angle, global_commands, hierarchy_nodes, local_commands, propagate, quat_rotate, reparent,
    resolve_local, BTreeSet, EntityId, Transform, TransformIntent, World,
};
use crate::{Plan, UiElement, WorldRotation};

#[derive(Clone, Copy)]
pub enum SelectionTransform {
    Move([f32; 3]),
    Rotate(WorldRotation),
    Scale(f32),
    Align(usize),
}

impl World {
    /// 中心按独立根的世界枢轴等权计算。不能把同选的后代再算成额外的枢轴。
    pub fn plan_selection_transform(
        &self,
        selection: &[EntityId],
        action: SelectionTransform,
    ) -> Result<Plan, String> {
        let roots = self.selection_roots(selection)?;
        let mut nodes = hierarchy_nodes(self);
        // 结构树允许修复孤儿；本操作禁止把孤儿当作世界原点下的正常分支。
        let mut verified = BTreeSet::new();
        for &id in selection {
            let mut next = Some(id);
            while let Some(entity) = next {
                if !verified.insert(entity) {
                    break;
                }
                let key = self.key(entity).ok_or_else(|| {
                    format!("Missing parent #{entity}. Repair the hierarchy first.")
                })?;
                if self.has::<UiElement>(key) {
                    return Err(format!("Edit HUD object #{entity} in the UI canvas."));
                }
                if !self.has::<Transform>(key) {
                    return Err(format!("Add a local transform to #{entity} first."));
                }
                next = nodes
                    .get(&entity)
                    .ok_or_else(|| format!("Add a world transform to #{entity} first."))?
                    .parent;
            }
        }
        let tops = reparent::tops(&nodes, roots.iter().copied());
        let baseline = propagate(&nodes, tops.iter().copied())
            .map_err(|_| "Invalid world pose in this selection")?;
        let center: [f32; 3] = std::array::from_fn(|axis| {
            (roots
                .iter()
                .map(|id| baseline.globals[id].position[axis] as f64)
                .sum::<f64>()
                / roots.len() as f64) as f32
        });
        let mut commands = Vec::new();
        for id in roots {
            let node = nodes.get_mut(&id).expect("checked root");
            let old = node.local;
            let p = baseline.globals[&id].position;
            let offset = std::array::from_fn(|i| p[i] - center[i]);
            let intent = TransformIntent::new(id);
            let intent = match action {
                SelectionTransform::Move(delta) => {
                    intent.position(std::array::from_fn(|i| p[i] + delta[i]))
                }
                SelectionTransform::Rotate(turn) => {
                    let delta = quat_rotate(axis_angle(turn.axis, turn.degrees), offset);
                    intent
                        .rotate(turn.axis, turn.degrees)
                        .position(std::array::from_fn(|i| center[i] + delta[i]))
                }
                SelectionTransform::Scale(factor) => {
                    if !factor.is_finite() || factor <= 0. {
                        return Err("Use a positive scale factor.".into());
                    }
                    intent
                        .scale(old.scale.map(|x| x * factor))
                        .position(std::array::from_fn(|i| center[i] + factor * offset[i]))
                }
                SelectionTransform::Align(axis) => {
                    if axis >= 3 {
                        return Err("Choose X, Y or Z.".into());
                    }
                    let mut target = p;
                    target[axis] = center[axis];
                    intent.position(target)
                }
            };
            intent.validate().map_err(|_| "Check transform values.")?;
            let parent = node.parent.map(|p| baseline.globals[&p]);
            let new = resolve_local(old, &intent, parent).map_err(|_| {
                format!("Cannot transform #{id}. Check the parent scale and input values.")
            })?;
            commands.extend(local_commands(id, &old, &new));
            node.local = new;
        }
        let next = propagate(&nodes, tops).map_err(|_| "Resulting world transform out of range")?;
        for id in next.order {
            global_commands(&mut commands, id, nodes[&id].global, next.globals[&id]);
        }
        Ok(self.plan(commands))
    }
}
