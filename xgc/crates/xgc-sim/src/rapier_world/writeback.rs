//! 动态体的求解器位姿属于世界空间，ECS 的 Transform 属于父节点空间。

use std::collections::HashMap;

use rapier3d::na::Matrix4;
use rapier3d::prelude::{RigidBody, RigidBodySet};
use xgc_base::EntityKey;
use xgc_world::{Transform, Velocity, World};

use super::bodies::{decompose, local_matrix, parent_key, BodyLink, BodySignature};
use super::RapierWorld;

#[derive(Default)]
pub(super) struct BodyWriteback {
    parented: Vec<EntityKey>,
    path: Vec<(EntityKey, Transform)>,
    poses: HashMap<EntityKey, PoseState>,
}

enum PoseState {
    Visiting,
    Resolved(Matrix4<f32>),
    Cycle,
}

impl RapierWorld {
    pub(super) fn pull_dynamic_bodies(&mut self, world: &mut World, skip_sleeping: bool) {
        self.body_writeback.parented.clear();
        for link in &self.links {
            if !link.dynamic {
                continue;
            }
            if skip_sleeping && world.is_physics_sleeping(link.key) {
                continue;
            }
            if link.has_parent {
                self.body_writeback.parented.push(link.key);
                continue;
            }
            if let Some(body) = self.bodies.get(link.body) {
                // 平坦场景沿原顺序直写，保留求解器原始分量与浮点位模式。
                write_pose(world, link.key, body, None);
            }
        }
        if !self.body_writeback.parented.is_empty() {
            self.body_writeback.pull_parented(
                world,
                &self.bodies,
                &self.links,
                self.built_signature.as_deref().unwrap_or_default(),
            );
        }
    }
}

impl BodyWriteback {
    fn pull_parented(
        &mut self,
        world: &mut World,
        bodies: &RigidBodySet,
        links: &[BodyLink],
        signatures: &[BodySignature],
    ) {
        // 只保留容量。组件换代、改挂或 KCC 运动后都必须重新读当前父链。
        self.poses.clear();
        for &start in &self.parented {
            self.path.clear();
            let mut key = start;
            let (mut parent_world, cycle) = loop {
                match self.poses.get(&key) {
                    Some(PoseState::Resolved(matrix)) => break (Some(*matrix), false),
                    Some(PoseState::Visiting | PoseState::Cycle) => break (None, true),
                    None => {}
                }
                let Some(local) = world.get::<Transform>(key).copied() else {
                    break (None, false);
                };
                self.path.push((key, local));
                self.poses.insert(key, PoseState::Visiting);
                let Some(parent) = parent_key(world, key) else {
                    break (None, false);
                };
                key = parent;
            };

            // 先更正祖先的局部姿态，再把它保留了缩放的矩阵传给后代。
            for &(key, original) in self.path.iter().rev() {
                let transform = parented_body(world, key, bodies, links, signatures)
                    .and_then(|body| write_pose(world, key, body, parent_world.as_ref()))
                    .unwrap_or(original);
                if cycle {
                    // 环及其后代没有可逆推的世界基准，退回原始求解器位姿。
                    self.poses.insert(key, PoseState::Cycle);
                    continue;
                }
                let local = local_matrix(&transform);
                let matrix = parent_world.map_or(local, |parent| parent * local);
                self.poses.insert(key, PoseState::Resolved(matrix));
                parent_world = Some(matrix);
            }
        }
    }
}

fn parented_body<'a>(
    world: &World,
    key: EntityKey,
    bodies: &'a RigidBodySet,
    links: &[BodyLink],
    signatures: &[BodySignature],
) -> Option<&'a RigidBody> {
    let id = world.entity(key)?;
    let index = signatures
        .binary_search_by_key(&id.raw(), |signature| signature.0)
        .ok()?;
    let link = &links[index];
    // 根刚体已经直写；普通祖先直接用 ECS，不能用旧代际的刚体句柄。
    if !link.dynamic || !link.has_parent || link.key != key {
        return None;
    }
    bodies.get(link.body)
}

#[inline]
fn write_pose(
    world: &mut World,
    key: EntityKey,
    body: &RigidBody,
    parent: Option<&Matrix4<f32>>,
) -> Option<Transform> {
    let position = body.position();
    let rotation = position.rotation;
    let linear = body.linvel();
    let written = world.get_mut::<Transform>(key).map(|transform| {
        let solver = Transform {
            position: [
                position.translation.x,
                position.translation.y,
                position.translation.z,
            ],
            rotation: [rotation.i, rotation.j, rotation.k, rotation.w],
            scale: [1.0; 3],
        };
        let local = parent
            .and_then(|parent| local_pose(parent, &solver))
            .unwrap_or(solver);
        transform.position = local.position;
        transform.rotation = local.rotation;
        *transform
    });
    if let Some(velocity) = world.get_mut::<Velocity>(key) {
        velocity.linear = [linear.x, linear.y, linear.z];
    }
    written
}

fn local_pose(parent: &Matrix4<f32>, solver: &Transform) -> Option<Transform> {
    let determinant = parent.determinant();
    if !determinant.is_finite() || determinant.abs() <= 1e-12 {
        return None;
    }
    let local = parent.try_inverse()? * local_matrix(solver);
    if !local.iter().all(|value| value.is_finite()) {
        return None;
    }
    let pose = decompose(&local);
    pose.rotation
        .iter()
        .all(|value| value.is_finite())
        .then_some(pose)
}
