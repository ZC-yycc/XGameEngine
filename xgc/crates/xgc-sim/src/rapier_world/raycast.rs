//! 射线查询读取托管碰撞体记录的实体和层号，忽略传感器，按成员位过滤并可排除自身刚体。

use rapier3d::na::{Point3, Vector3};
use rapier3d::prelude::*;
use xgc_base::EntityId;
use xgc_world::{RaycastHit, RaycastQuery};

use super::RapierWorld;

impl RapierWorld {
    /// 同步查询本步物理状态。没有命中、方向退化或参数非有限时返回 `None`。
    pub fn raycast(&self, query: &RaycastQuery) -> Option<RaycastHit> {
        if !query.max_distance.is_finite() || query.max_distance < 0.0 {
            return None;
        }
        if !query.origin.iter().all(|value| value.is_finite())
            || !query.direction.iter().all(|value| value.is_finite())
        {
            return None;
        }
        let direction = Vector3::new(query.direction[0], query.direction[1], query.direction[2]);
        let length_squared = direction.norm_squared();
        if !length_squared.is_finite() || length_squared <= 1e-12 {
            return None;
        }
        let direction = direction / length_squared.sqrt();
        let origin = Point3::new(query.origin[0], query.origin[1], query.origin[2]);
        let ray = Ray::new(origin, direction);

        // 自身排除按刚体句柄走，避免在谓词里反复比对实体；层过滤仍只看成员位，
        // 与碰撞求解使用的碰撞矩阵无关。
        let mut filter = QueryFilter::default().exclude_sensors();
        if let Some(entity) = query.exclude_entity {
            if let Some(body) = self.body_of_entity(entity) {
                filter = filter.exclude_rigid_body(body);
            }
        }
        let layer_mask = query.layer_mask;
        let predicate = move |handle: ColliderHandle, _: &Collider| match layer_mask {
            None => true,
            Some(mask) => self
                .collider_entity_layer(handle)
                .is_some_and(|(_, layer)| (1u32 << layer) & mask != 0),
        };
        if layer_mask.is_some() {
            filter = filter.predicate(&predicate);
        }
        let (handle, intersection) = self.query.cast_ray_and_get_normal(
            &self.bodies,
            &self.colliders,
            &ray,
            query.max_distance,
            true,
            filter,
        )?;
        let distance = intersection.time_of_impact;
        let point = [
            origin.x + direction.x * distance,
            origin.y + direction.y * distance,
            origin.z + direction.z * distance,
        ];
        let normal = intersection.normal;
        Some(RaycastHit {
            entity: self.collider_entity_layer(handle).map(|(entity, _)| entity),
            distance,
            point,
            normal: [normal.x, normal.y, normal.z],
            is_sensor: self.colliders[handle].is_sensor(),
        })
    }

    fn body_of_entity(&self, entity: EntityId) -> Option<RigidBodyHandle> {
        self.links
            .iter()
            .find(|link| link.entity == entity)
            .map(|link| link.body)
            .or_else(|| {
                self.characters
                    .iter()
                    .find(|link| link.entity == entity)
                    .map(|link| link.body)
            })
            .or_else(|| {
                self.slopes
                    .iter()
                    .find(|link| link.entity == entity)
                    .map(|link| link.body)
            })
    }

    fn collider_entity_layer(&self, handle: ColliderHandle) -> Option<(EntityId, u8)> {
        self.links
            .iter()
            .find(|link| link.collider == handle)
            .map(|link| (link.entity, link.layer))
            .or_else(|| {
                self.characters
                    .iter()
                    .find(|link| link.collider == handle)
                    .map(|link| (link.entity, link.layer))
            })
            .or_else(|| {
                self.slopes
                    .iter()
                    .find(|link| link.collider == handle)
                    .map(|link| (link.entity, link.layer))
            })
    }
}
