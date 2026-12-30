use xgc_world::{
    Animator, CharacterController, Component, PhysicsBody, Transform, Velocity, World,
};

use super::{System, SystemAccess};
use crate::animation_events::crossed_events;

#[path = "hierarchy.rs"]
mod hierarchy;
pub use hierarchy::HierarchySystem;

/// 角色起跳：消费 `jump` 请求，踩地时写入竖直速度。
#[derive(Clone, Copy, Debug, Default)]
pub struct CharacterJumpSystem;

impl System for CharacterJumpSystem {
    fn name(&self) -> &'static str {
        "character_jump"
    }

    fn access(&self) -> SystemAccess {
        SystemAccess {
            reads: vec![CharacterController::ID],
            writes: vec![Velocity::ID, CharacterController::ID],
        }
    }

    fn run(&mut self, world: &mut World, _dt: f32) {
        world.for_each2_mut::<Velocity, CharacterController>(|_, velocity, controller| {
            if controller.jump {
                if controller.grounded {
                    velocity.linear[1] = controller.jump_velocity;
                    controller.grounded = false;
                }
                controller.jump = false;
            }
        });
    }
}

/// 动画时钟：自动播放的 Animator 按 speed 推进，duration 有效时循环 / 截断。
///
/// 时钟推进后立刻做一次事件穿越判定（`from → to` 用**钳制前**的原始时间），
/// 命中写进 `World` 的瞬态动画事件队列。宿主阶段在动画系统之前，所以这批
/// 事件由**下一个固定步**的宿主消费。
/// 调度里没有第二个宿主阶段；把动画系统挪到宿主前会反过来打乱脚本驱动的
/// 状态机时序，代价更大，因此接受这一帧延迟并写进不变量。
#[derive(Clone, Debug, Default)]
pub struct AnimatorSystem {
    /// 由宿主按场景装载，按模型隔离同名剪辑。
    pub(crate) durations:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, f32>>,
    changes: Vec<(xgc_base::EntityKey, f32)>,
    spans: Vec<(xgc_base::EntityKey, [f32; 2])>,
    /// 刚好整圈落在零点时，零秒事件已经在上一步派发。
    ended_at_zero: std::collections::HashMap<xgc_base::EntityKey, String>,
    /// 每帧复用的命中缓冲；稳态不分配。
    fired: Vec<(xgc_base::EntityKey, String)>,
    /// 每个实体复用的下标缓冲；稳态不分配。
    indices: Vec<usize>,
}

impl System for AnimatorSystem {
    fn runs_after_host(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "animation"
    }

    fn access(&self) -> SystemAccess {
        SystemAccess {
            reads: vec![
                xgc_world::AnimationState::ID,
                xgc_world::MeshRenderer::ID,
                xgc_world::LodGroup::ID,
            ],
            writes: vec![Animator::ID],
        }
    }

    fn run(&mut self, world: &mut World, dt: f32) {
        // 旧的瞬态事件已被本步的宿主消费完（宿主在动画之前），这里才是
        // "安全清空点"：清早了宿主看不到，清晚了下一帧会重复派发。
        world.clear_animation_events();
        if !self.durations.is_empty() {
            world.for_each2::<xgc_world::AnimationState, Animator>(|key, state, a| {
                if state.machine.is_empty() {
                    return;
                }
                let Some(clips) = world.primary_model(key).and_then(|m| self.durations.get(m))
                else {
                    return;
                };
                let duration = clips.get(&a.clip).copied().unwrap_or(0.);
                if a.duration != duration {
                    self.changes.push((key, duration));
                }
            });
            for (key, duration) in self.changes.drain(..) {
                if let Some(a) = world.get_mut::<Animator>(key) {
                    a.duration = duration;
                }
            }
        }
        self.ended_at_zero.retain(|&key, clip| {
            world
                .get::<Animator>(key)
                .is_some_and(|a| a.time == 0. && a.clip == *clip && !a.events.is_empty())
        });
        let mut fired = std::mem::take(&mut self.fired);
        let mut indices = std::mem::take(&mut self.indices);
        fired.clear();
        world.for_each_mut::<Animator>(|key, animator| {
            if !animator.autoplay {
                return;
            }
            let from = animator.time;
            let to = from + animator.speed * dt;
            if !animator.root_motion.is_empty() {
                let end = if animator.looping || animator.duration <= 0. {
                    to
                } else {
                    to.min(animator.duration)
                };
                self.spans.push((key, [from, end]));
            }
            // 叠加层有独立时钟，即使基础层速度为零，呼吸和弹跳仍按自己的速度播放。
            if !animator.additive_clip.is_empty() && animator.additive_speed > 0.0 {
                animator.additive_time += animator.additive_speed * dt;
            }
            if animator.blend_duration > 0.0 {
                animator.blend_elapsed += dt;
                // 淡出剪辑继续按自己的时钟播放，避免混合姿势在过渡期间停顿。
                animator.blend_from_time += dt * animator.blend_from_speed;
                if animator.blend_elapsed >= animator.blend_duration {
                    animator.blend_duration = 0.0;
                    animator.blend_elapsed = 0.0;
                    animator.blend_from.clear();
                    animator.blend_from_time = 0.0;
                    animator.blend_from_speed = 1.0;
                    animator.blend_from_looping = true;
                }
            }
            if animator.duration > 0.0 {
                if animator.looping {
                    animator.time = to.rem_euclid(animator.duration);
                } else {
                    animator.time = to.min(animator.duration);
                }
            } else {
                animator.time = to;
            }
            if animator.events.is_empty() {
                return;
            }
            indices.clear();
            crossed_events(
                &animator.events,
                from,
                to,
                animator.duration,
                animator.looping,
                from == 0.0 && !self.ended_at_zero.contains_key(&key),
                &mut indices,
            );
            if animator.time == 0. && animator.duration > 0. {
                self.ended_at_zero
                    .entry(key)
                    .or_insert_with(|| animator.clip.clone());
            } else {
                self.ended_at_zero.remove(&key);
            }
            for &index in &indices {
                if let Some(event) = animator.events.get(index) {
                    fired.push((key, event.name.clone()));
                }
            }
        });
        for (key, span) in self.spans.drain(..) {
            world.record_animation_span(key, span);
        }
        for (key, name) in fired.drain(..) {
            if let Some(entity) = world.entity(key) {
                world.push_animation_event(xgc_world::FiredAnimEvent { entity, name });
            }
        }
        self.fired = fired;
        self.indices = indices;
    }
}

/// 只推进普通实体和按速度驱动的运动学体。静态体不能与碰撞几何脱离，
/// 动态体由 Rapier 写回，角色由 KCC 推进。
#[derive(Clone, Copy, Debug)]
pub struct VelocitySystem {
    pub threads: usize,
}

impl Default for VelocitySystem {
    fn default() -> Self {
        Self::new(1)
    }
}

impl VelocitySystem {
    pub fn new(threads: usize) -> Self {
        Self {
            threads: threads.max(1),
        }
    }
}

impl System for VelocitySystem {
    fn name(&self) -> &'static str {
        "velocity"
    }

    fn access(&self) -> SystemAccess {
        SystemAccess {
            reads: vec![Velocity::ID, CharacterController::ID, PhysicsBody::ID],
            writes: vec![Transform::ID],
        }
    }

    fn run(&mut self, world: &mut World, dt: f32) {
        world.for_each_velocity_target(self.threads, |transform, velocity| {
            for (position, speed) in transform.position.iter_mut().zip(velocity.linear) {
                *position += speed * dt;
            }
        });
    }
}
