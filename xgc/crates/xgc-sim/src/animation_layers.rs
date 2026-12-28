//! 动画混合层：推进每层自己的状态机 / 时钟 / 淡入，把结果写回组件。
//!
//! 组件同时保存配置与运行状态。每层有独立状态机和时钟，脚本按层名修改权重与参数。
//! 这里原地推进层栈，渲染侧按关节遮罩合成姿势，实体 `Transform` 不受混合层影响。

use xgc_world::{AnimLayer, AnimationLayers, Animator, Component, World, WriteSet};

use super::{System, SystemAccess};

#[derive(Clone, Copy, Debug, Default)]
pub struct AnimationLayerSystem;

impl System for AnimationLayerSystem {
    fn runs_after_host(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "animation_layers"
    }

    fn access(&self) -> SystemAccess {
        SystemAccess {
            reads: vec![Animator::ID],
            writes: vec![AnimationLayers::ID],
        }
    }

    fn supports_parted(&self) -> bool {
        true
    }

    fn run_parted(&mut self, world: &World, writes: &mut WriteSet, dt: f32) {
        let mut autoplay = std::collections::BTreeMap::new();
        world.for_each::<Animator>(|key, animator| {
            autoplay.insert(key, animator.autoplay);
        });
        writes.for_each_mut::<AnimationLayers>(|key, layers| {
            if let Some(&autoplay) = autoplay.get(&key) {
                advance_layers(layers, autoplay, dt);
            }
        });
    }

    fn run(&mut self, world: &mut World, dt: f32) {
        world.for_each2_mut::<AnimationLayers, Animator>(|_, layers, animator| {
            advance_layers(layers, animator.autoplay, dt);
        });
    }
}

fn advance_layers(layers: &mut AnimationLayers, autoplay: bool, dt: f32) {
    for layer in &mut layers.layers {
        advance_layer(layer, autoplay, dt);
    }
}

/// 先切换状态并记录淡出来源，再推进时钟和混合。切换当帧就开始推进新状态，
/// 淡入权重为 `dt/duration`，否则过渡会延迟一帧。
fn advance_layer(layer: &mut AnimLayer, autoplay: bool, dt: f32) {
    if layer.name.is_empty() && layer.clip.is_empty() && layer.machine.is_none() {
        return;
    }
    let Some(machine) = layer.machine.as_ref().filter(|machine| machine.is_usable()) else {
        if autoplay {
            layer.time += dt * layer.speed.max(0.0);
        }
        return;
    };
    if layer.state.is_empty() {
        layer.state = machine.initial.clone();
    }
    if !autoplay {
        return;
    }
    if let Some(transition) = machine.transition_for(&layer.state, &layer.parameters) {
        if transition.to != layer.state {
            // 转移未指定时长时用本层 `fade_time`。淡出部分继续使用切换时的时钟、速度和循环方式。
            let duration = if transition.duration > 0.0 {
                transition.duration
            } else {
                layer.fade_time
            };
            let old = machine.state_def(&layer.state);
            let fades = duration > 0.0;
            if fades {
                layer.fade_from = old
                    .map(|state| state.clip.clone())
                    .unwrap_or_else(|| layer.clip.clone());
                layer.fade_from_time = layer.time;
                layer.fade_from_speed = old.map(|state| state.speed).unwrap_or(layer.speed);
                layer.fade_from_looping = old.map(|state| state.looping).unwrap_or(layer.looping);
                layer.fade_elapsed = 0.0;
                layer.fade_duration = duration;
            }
            layer.state.clone_from(&transition.to);
            layer.time = 0.0;
            if !fades {
                layer.clear_fade();
            }
        }
    }
    layer.time += dt * layer.effective_speed();
    if layer.fade_duration > 0.0 {
        layer.fade_from_time += dt * layer.fade_from_speed;
        layer.fade_elapsed += dt;
        if layer.fade_elapsed >= layer.fade_duration {
            layer.clear_fade();
        }
    }
}
