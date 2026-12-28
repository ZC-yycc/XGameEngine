//! 动画状态机：按数值参数选择转换，把状态对应的 clip 写回 Animator。

use xgc_world::{AnimationState, Animator, Component, World};

use super::{System, SystemAccess};

#[derive(Clone, Copy, Debug, Default)]
pub struct AnimationStateSystem;

impl System for AnimationStateSystem {
    fn runs_after_host(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "animation_state"
    }

    fn access(&self) -> SystemAccess {
        SystemAccess {
            reads: Vec::new(),
            writes: vec![AnimationState::ID, Animator::ID],
        }
    }

    fn run(&mut self, world: &mut World, dt: f32) {
        world.for_each2_mut::<AnimationState, Animator>(|_, state, animator| {
            let machine = &state.machine;
            if machine.is_empty() {
                return;
            }
            if state.state.is_empty() {
                state.state.clone_from(&machine.initial);
            }
            let current = state.state.as_str();
            if let Some(transition) = machine.transition_for(current, &state.parameters) {
                if transition.to != current {
                    // 转移可以单独指定时长，未指定时使用 Animator.fade_time。
                    let duration = if transition.duration > 0.0 {
                        transition.duration
                    } else {
                        animator.fade_time
                    };
                    // 淡出部分继续使用切换时的时钟、速度和循环方式，避免受新状态调速影响。
                    let from = machine
                        .state_def(current)
                        .map(|definition| definition.clip.clone())
                        .unwrap_or_else(|| animator.clip.clone());
                    if duration > 0.0 {
                        animator.blend_from = from;
                        animator.blend_from_time = animator.time;
                        animator.blend_from_speed = animator.speed;
                        animator.blend_from_looping = animator.looping;
                        animator.blend_elapsed = 0.0;
                        animator.blend_duration = duration;
                    } else {
                        // 硬切：旧侧直接消失，别留着上一条过渡的残影。
                        animator.blend_from.clear();
                        animator.blend_from_time = 0.0;
                        animator.blend_from_speed = 1.0;
                        animator.blend_from_looping = true;
                        animator.blend_elapsed = 0.0;
                        animator.blend_duration = 0.0;
                    }
                    state.state.clone_from(&transition.to);
                    state.time = 0.0;
                    // 切换后将新剪辑相位归零，避免从前一剪辑的相位中途接入。
                    animator.time = 0.0;
                }
            }
            state.time += dt;
            if let Some(definition) = machine.state_def(&state.state) {
                animator.clip = definition.clip.clone();
                animator.looping = definition.looping;
                animator.speed = definition.speed;
            }
        });
    }
}
