//! 复用建体时的父链、形状与位姿。几何取自碰撞库，不依赖模型或首次模拟步。
use super::{bodies::collider_shape, body_world_transform, isometry};
use rapier3d::{na::Isometry3, parry::shape::TypedShape, prelude::SharedShape};
use xgc_base::EntityKey;
use xgc_world::{PhysicsBody, World};

/// 编辑态按建体规则预览，暂停时从当前物理步复制实际已建的形状和位姿。
pub struct ColliderSnapshot {
    shape: SharedShape,
    pose: Isometry3<f32>,
    pub sensor: bool,
}

impl ColliderSnapshot {
    pub fn read(world: &World, key: EntityKey) -> Result<Self, &'static str> {
        let Some(def) = world.get::<PhysicsBody>(key) else {
            if let Some(c) = world.get::<xgc_world::CharacterController>(key) {
                let pose = world
                    .get::<xgc_world::Transform>(key)
                    .ok_or("Missing local transform")?;
                let pose = super::characters::character_isometry(
                    pose,
                    crate::center_height(c),
                    crate::rest_gap(c),
                );
                return Self::checked(SharedShape::new(crate::character_capsule(c)), pose, false);
            }
            if let Some(slope) = world.get::<xgc_world::Slope>(key) {
                if !super::slopes::valid(slope) {
                    return Err("Invalid slope dimensions");
                }
                return Self::checked(
                    super::slopes::slope_shape(slope),
                    super::slopes::slope_isometry(slope),
                    false,
                );
            }
            return Err("Missing rigid body");
        };
        let pose = body_world_transform(world, key).ok_or("Missing local transform")?;
        def.validate_dimensions()?;
        let (shape, _) = collider_shape(def, pose.scale);
        Self::checked(shape, isometry(&pose), def.is_sensor)
    }

    pub(super) fn checked(
        shape: SharedShape,
        pose: Isometry3<f32>,
        sensor: bool,
    ) -> Result<Self, &'static str> {
        let bounds = shape.compute_aabb(&pose);
        if !bounds
            .mins
            .iter()
            .chain(bounds.maxs.iter())
            .chain(bounds.extents().iter())
            .all(|v| v.is_finite())
        {
            return Err("Invalid collider bounds");
        }
        Ok(Self {
            shape,
            pose,
            sensor,
        })
    }

    /// 沿形状自身的三个轴量整边长，旋转不改变读数。胶囊长度包含两端球冠。
    pub fn size(&self) -> [f32; 3] {
        self.shape.compute_local_aabb().extents().into()
    }

    /// 世界包围盒只用于聚焦，轮廓仍沿碰撞体的旋转方向绘制。
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let bounds = self.shape.compute_aabb(&self.pose);
        (bounds.mins.into(), bounds.maxs.into())
    }

    pub fn edges(&self) -> impl Iterator<Item = [[f32; 3]; 2]> {
        let (mut vertices, edges) = match self.shape.as_typed_shape() {
            TypedShape::Cuboid(s) => s.to_outline(),
            TypedShape::Ball(s) => s.to_outline(48),
            TypedShape::Capsule(s) => s.to_outline(48),
            TypedShape::Cylinder(s) => s.to_outline(48),
            _ => unreachable!("建体只使用盒、球、胶囊和圆柱"),
        };
        for v in &mut vertices {
            *v = self.pose * *v;
        }
        edges
            .into_iter()
            .map(move |edge| edge.map(|i| vertices[i as usize].into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RapierWorld;
    use xgc_world::{GlobalTransform, Parent, Transform};

    #[test]
    fn outlines_follow_the_built_collider_even_with_stale_world_transform() {
        for (name, size) in [
            ("auto", [3., 4., 5.]),
            ("unknown", [3., 4., 5.]),
            ("cuboid", [1., 2., 3.]),
            ("ball", [0.5; 3]),
            ("capsule", [0.5, 2.5, 0.5]),
            ("cylinder", [0.5, 2., 0.5]),
        ] {
            let mut world = World::new();
            let q = std::f32::consts::FRAC_1_SQRT_2;
            let parent = world.spawn((Transform {
                position: [2., -3., 4.],
                rotation: [0., 0., q, q],
                scale: [-6., 8., 10.],
            },));
            let key = world.spawn((
                Parent {
                    entity: world.entity(parent).unwrap(),
                },
                Transform {
                    position: [0.5, 0., 0.],
                    scale: [0.5; 3],
                    ..Default::default()
                },
                GlobalTransform::default(),
                PhysicsBody {
                    shape: name.into(),
                    half_extents: [0.5, 1., 1.5],
                    radius: 0.25,
                    half_height: 1.,
                    is_sensor: true,
                    ..Default::default()
                },
            ));
            let view = ColliderSnapshot::read(&world, key).unwrap();
            let mut sim = RapierWorld::new();
            sim.ensure_built(&world);
            let physical = &sim.colliders[sim.links[0].collider];
            assert!(view.sensor && physical.is_sensor());
            let bounds = physical.compute_aabb();
            assert_eq!(view.bounds(), (bounds.mins.into(), bounds.maxs.into()));
            let mut lo = [f32::INFINITY; 3];
            let mut hi = [f32::NEG_INFINITY; 3];
            for v in view.edges().flatten() {
                for i in 0..3 {
                    lo[i] = lo[i].min(v[i]);
                    hi[i] = hi[i].max(v[i]);
                }
            }
            for i in 0..3 {
                assert!((view.size()[i] - size[i]).abs() < 0.00001, "{name}");
                assert!((lo[i] - bounds.mins[i]).abs() < 0.00001, "{name} {lo:?}");
                assert!((hi[i] - bounds.maxs[i]).abs() < 0.00001, "{name} {hi:?}");
            }
        }
    }
}
