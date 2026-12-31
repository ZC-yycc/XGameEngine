//! 沿层、状态和转场逐层对位。对位失败必须中止整批，不能回退到相同下标。
pub(super) mod bindings;
use super::read_component;
use crate::{
    AnimLayer, AnimationLayers, AnimationState, Component, ComponentId, EntityData, FieldPath,
    StateMachine, TransitionKey, World,
};
use std::collections::BTreeMap;
use xgc_base::EntityId;

fn unique<T>(items: &[T], matches: impl Fn(&T) -> bool) -> Result<usize, String> {
    let mut found = items.iter().enumerate().filter(|(_, v)| matches(v));
    let (i, _) = found.next().ok_or("动画图找不到对应项")?;
    if found.next().is_some() {
        return Err("动画图存在多个对应项".into());
    }
    Ok(i)
}

fn named(name: &str) -> Result<&str, String> {
    if name.trim().is_empty() {
        Err("动画图缺少名称".into())
    } else {
        Ok(name)
    }
}

#[derive(Clone, Copy)]
struct Machine<'a> {
    data: &'a StateMachine,
    parameters: &'a BTreeMap<String, f32>,
}

impl<'a> Machine<'a> {
    fn layer(layer: &'a AnimLayer) -> Option<Self> {
        Some(Self {
            data: layer.machine.as_ref()?,
            parameters: &layer.parameters,
        })
    }
    fn base(state: &'a AnimationState) -> Self {
        Self {
            data: &state.machine,
            parameters: &state.parameters,
        }
    }
    fn state(self, name: &str) -> Result<usize, String> {
        let name = named(name)?;
        unique(&self.data.states, |s| s.name == name)
    }
    fn edge(self, key: &TransitionKey) -> Result<usize, String> {
        self.state(&key.to)?;
        if let Some(from) = &key.from {
            self.state(from)?;
        }
        if let Some(test) = &key.test {
            if !self.parameters.contains_key(named(test.parameter())?) {
                return Err("转场条件引用了缺失的参数".into());
            }
        }
        unique(&self.data.transitions, |edge| edge.key() == *key)
    }
    fn locate(self, next: Self, list: &str, index: usize) -> Result<usize, String> {
        match list {
            "states" => {
                let name = &self.data.states.get(index).ok_or("缺少状态")?.name;
                self.state(name)?;
                next.state(name)
            }
            "transitions" => {
                let key = self.data.transitions.get(index).ok_or("缺少转场")?.key();
                self.edge(&key)?;
                next.edge(&key)
            }
            _ => Err("未登记的动画图列表".into()),
        }
    }
}

fn layers(
    path: &FieldPath,
    from: &AnimationLayers,
    to: &AnimationLayers,
) -> Result<String, String> {
    let mut selected = None;
    let result = path.map_indices(|list, index| {
        if list == "layers" {
            let layer = from.layers.get(index).ok_or("缺少动画层")?;
            let name = named(&layer.name)?;
            unique(&from.layers, |l| l.name == name)?;
            let i = unique(&to.layers, |l| l.name == name)?;
            selected = Some((layer, &to.layers[i]));
            return Ok(i);
        }
        let (a, b) = selected.ok_or("未指定动画层")?;
        if list == "mask" {
            // 遮罩是有序名字列表，没有独立身份。改序后不能逐位置复原。
            if a.mask != b.mask {
                return Err("骨骼遮罩已变化，请对照整份遮罩".into());
            }
            return Ok(index);
        }
        let src = Machine::layer(a).ok_or("实例缺少层状态机")?;
        let dst = Machine::layer(b).ok_or("来源缺少层状态机")?;
        src.locate(dst, list, index)
    })?;
    if let Some((a, b)) = selected {
        // 直放剪辑的速度、循环和状态机里的字段不能跨模式映射。
        if a.usable_machine().is_some() != b.usable_machine().is_some()
            && !result.ends_with(".weight")
            && !result.ends_with(".name")
        {
            return Err("对应动画层的驱动模式不同".into());
        }
    }
    Ok(result)
}

fn stored<T: Component>(row: &EntityData) -> Result<T, String> {
    let data = row
        .components
        .iter()
        .find(|c| c.component == T::ID)
        .ok_or("来源缺少动画组件")?;
    read_component(data)
}

pub(super) fn paths(
    world: &World,
    first: EntityId,
    entity: EntityId,
    source: &EntityData,
    component: ComponentId,
    path: &FieldPath,
) -> Result<(String, String), String> {
    let anchor = world.key(first).ok_or("找不到首个实例")?;
    let local = world.key(entity).ok_or("找不到实例")?;
    if component == AnimationLayers::ID {
        let from = world
            .get::<AnimationLayers>(anchor)
            .ok_or("首项没有动画层")?;
        let to = world
            .get::<AnimationLayers>(local)
            .ok_or("实例没有动画层")?;
        let target = stored::<AnimationLayers>(source)?;
        return Ok((layers(path, from, to)?, layers(path, from, &target)?));
    }
    let base = world
        .get::<AnimationState>(anchor)
        .ok_or("首项没有状态机")?;
    let instance = world.get::<AnimationState>(local).ok_or("实例没有状态机")?;
    let target = stored::<AnimationState>(source)?;
    let map = |state: &AnimationState| {
        path.map_indices(|list, i| Machine::base(base).locate(Machine::base(state), list, i))
    };
    Ok((map(instance)?, map(&target)?))
}
