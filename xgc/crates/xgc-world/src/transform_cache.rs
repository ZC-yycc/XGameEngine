//! `Transform` 的字段分列读缓存。
//!
//! M0 的百万字段读要求读取 100 万个实体的 `position[0]` 中位数不超过 1 ms。
//! 40 B 的 AoS `Transform` 每次只取 4 B 会让 CPU 顺序扫描 40 MB，实测约 2 ms；
//! 把字段拆成连续列后，只读单个字段的闭包让 LLVM 消掉未用字段的加载，实测能
//! 进入 1 ms。缓存只是 `World::for_each` 的读特化：值仍以各 archetype 的
//! `Vec<Transform>` 为唯一真相源，任何可能改写入这些列或行布局的路径都会
//! 推进代际，下一次读按当前列重建，不改变实体顺序和值语义。
//!
//! 读遍历在锁内只克隆 `Arc`，遍历前释放锁，闭包里再进 `for_each` 不会死锁。

use std::sync::Arc;

use xgc_base::EntityKey;
use xgc_reflect::Component;

use crate::{Transform, World};

/// 一个 archetype 的 `Transform` 字段分列快照。
pub(crate) struct TransformColumns {
    len: usize,
    pos_x: Vec<f32>,
    pos_y: Vec<f32>,
    pos_z: Vec<f32>,
    rot_x: Vec<f32>,
    rot_y: Vec<f32>,
    rot_z: Vec<f32>,
    rot_w: Vec<f32>,
    scale_x: Vec<f32>,
    scale_y: Vec<f32>,
    scale_z: Vec<f32>,
}

impl TransformColumns {
    fn build(values: &[Transform]) -> Self {
        let mut columns = Self {
            len: values.len(),
            pos_x: Vec::with_capacity(values.len()),
            pos_y: Vec::with_capacity(values.len()),
            pos_z: Vec::with_capacity(values.len()),
            rot_x: Vec::with_capacity(values.len()),
            rot_y: Vec::with_capacity(values.len()),
            rot_z: Vec::with_capacity(values.len()),
            rot_w: Vec::with_capacity(values.len()),
            scale_x: Vec::with_capacity(values.len()),
            scale_y: Vec::with_capacity(values.len()),
            scale_z: Vec::with_capacity(values.len()),
        };
        for value in values {
            columns.pos_x.push(value.position[0]);
            columns.pos_y.push(value.position[1]);
            columns.pos_z.push(value.position[2]);
            columns.rot_x.push(value.rotation[0]);
            columns.rot_y.push(value.rotation[1]);
            columns.rot_z.push(value.rotation[2]);
            columns.rot_w.push(value.rotation[3]);
            columns.scale_x.push(value.scale[0]);
            columns.scale_y.push(value.scale[1]);
            columns.scale_z.push(value.scale[2]);
        }
        columns
    }

    /// 按行序拼回临时 `Transform` 交给闭包。
    ///
    /// 先把所有列裁到同一长度再按 `entities.iter().enumerate()` 的下标取值，
    /// 编译器能证明下标不越界，省掉每行 10 次边界检查；闭包只读部分字段时，
    /// 未用字段的加载也会被 SROA 消掉。
    #[inline]
    pub(crate) fn for_each<F: FnMut(EntityKey, &Transform)>(
        &self,
        entities: &[EntityKey],
        visit: &mut F,
    ) {
        let rows = entities.len().min(self.len);
        let entities = &entities[..rows];
        let pos_x = &self.pos_x[..rows];
        let pos_y = &self.pos_y[..rows];
        let pos_z = &self.pos_z[..rows];
        let rot_x = &self.rot_x[..rows];
        let rot_y = &self.rot_y[..rows];
        let rot_z = &self.rot_z[..rows];
        let rot_w = &self.rot_w[..rows];
        let scale_x = &self.scale_x[..rows];
        let scale_y = &self.scale_y[..rows];
        let scale_z = &self.scale_z[..rows];
        for (row, &key) in entities.iter().enumerate() {
            let value = Transform {
                position: [pos_x[row], pos_y[row], pos_z[row]],
                rotation: [rot_x[row], rot_y[row], rot_z[row], rot_w[row]],
                scale: [scale_x[row], scale_y[row], scale_z[row]],
            };
            visit(key, &value);
        }
    }
}

/// 世界级读缓存：`columns[archetype]` 与该 archetype 的 `Transform` 列一一对应。
pub(crate) struct TransformCache {
    generation: u64,
    columns: Vec<Option<TransformColumns>>,
}

impl TransformCache {
    pub(crate) fn empty() -> Self {
        Self {
            generation: u64::MAX,
            columns: Vec::new(),
        }
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn columns(&self) -> &[Option<TransformColumns>] {
        &self.columns
    }
}

impl World {
    /// 标记 `Transform` 快照已过期。只增不减；代际不匹配时下一次读重建。
    pub(crate) fn invalidate_transform_cache(&mut self) {
        self.transform_cache_generation = self.transform_cache_generation.wrapping_add(1);
    }

    /// 取当前代际的快照；命中缓存时只克隆 `Arc`，不碰锁外的任何列。
    pub(crate) fn transform_cache_snapshot(&self) -> Arc<TransformCache> {
        let mut guard = self
            .transform_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.generation() == self.transform_cache_generation {
            return Arc::clone(&guard);
        }
        let columns = self
            .archetypes
            .iter()
            .map(|archetype| {
                let column = archetype.columns.get(&Transform::ID)?;
                let values = column.as_any().downcast_ref::<Vec<Transform>>()?;
                Some(TransformColumns::build(values))
            })
            .collect();
        *guard = Arc::new(TransformCache {
            generation: self.transform_cache_generation,
            columns,
        });
        Arc::clone(&guard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CollisionLayer, Name, Velocity};

    fn transform(x: f32, y: f32, z: f32) -> Transform {
        Transform {
            position: [x, y, z],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0, 1.0, 1.0],
        }
    }

    fn sum_position_x(world: &World) -> f64 {
        let mut sum = 0.0;
        world.for_each::<Transform>(|_, transform| {
            sum += f64::from(transform.position[0]);
        });
        sum
    }

    #[test]
    fn cached_reads_match_direct_values_across_archetypes() {
        let mut world = World::new();
        let a = world.spawn((transform(1.0, 2.0, 3.0), Velocity::default()));
        let b = world.spawn((
            transform(4.0, 5.0, 6.0),
            Velocity::default(),
            Name { value: "b".into() },
        ));
        let c = world.spawn((transform(7.0, 8.0, 9.0),));
        // 预热快照后删中间实体，验证 swap_remove 后的行对齐。
        let d = world.spawn((transform(10.0, 11.0, 12.0), Velocity::default()));
        assert!(world.despawn(a));

        let mut visited = 0;
        world.for_each::<Transform>(|key, value| {
            assert_eq!(Some(value), world.get::<Transform>(key));
            visited += 1;
        });
        assert_eq!(visited, 3);
        assert_eq!(sum_position_x(&world), 4.0 + 7.0 + 10.0);
        assert_eq!(world.get::<Transform>(b).unwrap().position, [4.0, 5.0, 6.0]);
        assert_eq!(world.get::<Transform>(c).unwrap().position, [7.0, 8.0, 9.0]);
        assert_eq!(
            world.get::<Transform>(d).unwrap().position,
            [10.0, 11.0, 12.0]
        );

        let e = world.spawn((transform(13.0, 0.0, 0.0), Velocity::default()));
        assert_eq!(sum_position_x(&world), 4.0 + 7.0 + 10.0 + 13.0);
        world.despawn(e);
        assert_eq!(sum_position_x(&world), 4.0 + 7.0 + 10.0);
    }

    #[test]
    fn cached_reads_see_every_mutation_path() {
        let mut world = World::new();
        let key = world.spawn((
            transform(1.0, 0.0, 0.0),
            Velocity::default(),
            CollisionLayer::default(),
        ));
        let id = world.entity(key).unwrap();
        assert_eq!(sum_position_x(&world), 1.0);

        world.get_mut::<Transform>(key).unwrap().position[0] = 2.0;
        assert_eq!(sum_position_x(&world), 2.0);

        world.for_each_mut::<Transform>(|_, transform| {
            transform.rotation = [0.0, 0.0, 0.0, -1.0];
        });
        // 触不到 position 时缓存也必须更新 rotation。
        let mut rotation_w = 0.0;
        world.for_each::<Transform>(|_, transform| rotation_w += transform.rotation[3]);
        assert_eq!(rotation_w, -1.0);

        world.for_each2_mut::<Transform, Velocity>(|_, transform, velocity| {
            transform.position[0] += 3.0;
            velocity.linear[0] = 5.0;
        });
        assert_eq!(sum_position_x(&world), 5.0);

        world.for_each3_mut::<Transform, Velocity, CollisionLayer>(|_, transform, _, _| {
            transform.position[0] += 4.0;
        });
        assert_eq!(sum_position_x(&world), 9.0);

        world
            .set_field(
                id,
                Transform::ID,
                "position",
                &xgc_reflect::Value::Vec3([11.0, 0.0, 0.0]),
            )
            .unwrap();
        assert_eq!(sum_position_x(&world), 11.0);

        let set = world.extract_writes(&[Transform::ID]);
        assert_eq!(sum_position_x(&world), 0.0);
        assert!(world.get::<Transform>(key).is_none());
        world.restore_writes(set);
        assert_eq!(sum_position_x(&world), 11.0);
    }

    #[test]
    fn cached_reads_rebuild_after_snapshot_restore() {
        let mut world = World::new();
        world.spawn((transform(1.0, 0.0, 0.0),));
        let snapshot = world.snapshot();
        assert_eq!(sum_position_x(&world), 1.0);

        let key = world.spawn((transform(2.0, 0.0, 0.0),));
        assert_eq!(sum_position_x(&world), 3.0);
        world.get_mut::<Transform>(key).unwrap().position[0] = 20.0;
        assert_eq!(sum_position_x(&world), 21.0);

        world.restore_snapshot(&snapshot).unwrap();
        assert_eq!(sum_position_x(&world), 1.0);
    }

    #[test]
    fn cached_reads_are_reentrant_independent_of_lock_scope() {
        let mut world = World::new();
        world.spawn((transform(1.0, 0.0, 0.0), Velocity::default()));
        world.spawn((transform(2.0, 0.0, 0.0), Velocity::default()));

        let mut nested_sum = 0.0;
        let mut outer_visits = 0;
        let mut recursed = false;
        world.for_each::<Transform>(|key, value| {
            assert_eq!(Some(value), world.get::<Transform>(key));
            outer_visits += 1;
            if !recursed {
                recursed = true;
                let mut inner_visits = 0;
                world.for_each::<Velocity>(|_, _| inner_visits += 1);
                assert_eq!(inner_visits, 2);
                world.for_each::<Transform>(|_, inner| {
                    nested_sum += f64::from(inner.position[0]);
                });
            }
        });
        assert_eq!(outer_visits, 2);
        assert_eq!(nested_sum, 3.0);
    }
}
