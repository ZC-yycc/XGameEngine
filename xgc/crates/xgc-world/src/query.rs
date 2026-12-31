use xgc_base::{EntityId, EntityKey};
use xgc_reflect::{Component, ComponentId};

use super::{
    Archetype, BodyKind, CharacterController, Parent, PhysicsBody, Transform, Velocity, World,
};

mod hierarchy;
pub(super) use hierarchy::RootTransforms;

pub(crate) fn apply2_mut_arch<A: Component, B: Component>(
    arch: &mut Archetype,
    f: &mut impl FnMut(EntityKey, &mut A, &mut B),
) {
    if !arch.columns.contains_key(&A::ID) || !arch.columns.contains_key(&B::ID) {
        return;
    }
    let Some(mut a) = arch.columns.remove(&A::ID) else {
        return;
    };
    let Some(mut b) = arch.columns.remove(&B::ID) else {
        arch.columns.insert(A::ID, a);
        return;
    };
    {
        let a_values = a.as_any_mut().downcast_mut::<Vec<A>>();
        let b_values = b.as_any_mut().downcast_mut::<Vec<B>>();
        if let (Some(a_values), Some(b_values)) = (a_values, b_values) {
            for ((key, a), b) in arch
                .entities
                .iter()
                .copied()
                .zip(a_values.iter_mut())
                .zip(b_values.iter_mut())
            {
                f(key, a, b);
            }
        }
    }
    arch.columns.insert(A::ID, a);
    arch.columns.insert(B::ID, b);
}

pub(crate) fn apply3_mut_arch<A: Component, B: Component, C: Component>(
    arch: &mut Archetype,
    f: &mut impl FnMut(EntityKey, &mut A, &mut B, &mut C),
) {
    if !arch.columns.contains_key(&A::ID)
        || !arch.columns.contains_key(&B::ID)
        || !arch.columns.contains_key(&C::ID)
    {
        return;
    }
    let Some(mut a) = arch.columns.remove(&A::ID) else {
        return;
    };
    let Some(mut b) = arch.columns.remove(&B::ID) else {
        arch.columns.insert(A::ID, a);
        return;
    };
    let Some(mut c) = arch.columns.remove(&C::ID) else {
        arch.columns.insert(A::ID, a);
        arch.columns.insert(B::ID, b);
        return;
    };
    {
        let a_values = a.as_any_mut().downcast_mut::<Vec<A>>();
        let b_values = b.as_any_mut().downcast_mut::<Vec<B>>();
        let c_values = c.as_any_mut().downcast_mut::<Vec<C>>();
        if let (Some(a_values), Some(b_values), Some(c_values)) = (a_values, b_values, c_values) {
            for (((key, a), b), c) in arch
                .entities
                .iter()
                .copied()
                .zip(a_values.iter_mut())
                .zip(b_values.iter_mut())
                .zip(c_values.iter_mut())
            {
                f(key, a, b, c);
            }
        }
    }
    arch.columns.insert(A::ID, a);
    arch.columns.insert(B::ID, b);
    arch.columns.insert(C::ID, c);
}

impl World {
    /// 枚举持久 ID，顺序由 archetype 决定。组件条件可整组跳过不匹配的行。
    pub fn entity_ids(
        &self,
        component: Option<ComponentId>,
    ) -> impl Iterator<Item = EntityId> + '_ {
        self.archetypes
            .iter()
            .filter(move |arch| component.is_none_or(|id| arch.columns.contains_key(&id)))
            .flat_map(|arch| arch.entities.iter().copied())
            .filter_map(|key| self.entity(key))
    }

    /// 双组件不可变遍历；只访问同时含 `A`、`B` 的 archetype。
    pub fn for_each2<'a, A: Component, B: Component>(
        &'a self,
        mut f: impl FnMut(EntityKey, &'a A, &'a B),
    ) {
        self.for_each2_slice::<A, B>(|keys, a, b| {
            for ((key, a), b) in keys.iter().copied().zip(a).zip(b) {
                f(key, a, b);
            }
        });
    }

    /// 按非空原型借出两列与对应实体，三者同行，顺序与 for_each2 一致。
    /// 切片只在世界的不可变借用期间有效。结构变化后必须重新建立行号映射。
    pub fn for_each2_slice<'a, A: Component, B: Component>(
        &'a self,
        mut f: impl FnMut(&'a [EntityKey], &'a [A], &'a [B]),
    ) {
        for arch in self.archetypes.iter() {
            if arch.entities.is_empty() {
                continue;
            }
            let (Some(a), Some(b)) = (arch.columns.get(&A::ID), arch.columns.get(&B::ID)) else {
                continue;
            };
            let (Some(a), Some(b)) = (
                a.as_any().downcast_ref::<Vec<A>>(),
                b.as_any().downcast_ref::<Vec<B>>(),
            ) else {
                continue;
            };
            debug_assert_eq!(arch.entities.len(), a.len());
            debug_assert_eq!(a.len(), b.len());
            f(&arch.entities, a, b);
        }
    }

    // 可变查询不推进世界修订号。建体参数、挂载和父链都可能在闭包内改变。
    fn invalidate_query_inputs(&mut self, components: &[ComponentId]) {
        if components.contains(&Transform::ID) {
            self.transform_dirty_all = true;
            self.invalidate_transform_cache();
        }
        if components.contains(&PhysicsBody::ID) {
            self.physics_body_epoch = self.physics_body_epoch.wrapping_add(1);
        }
        if components.contains(&Parent::ID) {
            self.bump_hierarchy_epoch();
        }
        if components.contains(&crate::Script::ID) {
            self.script_epoch = self.script_epoch.wrapping_add(1);
        }
    }

    /// 双组件可变遍历。实现上临时移出两列，遍历后放回；`f` 里不要让 panic
    /// 逃逸，否则列会留在局部变量里。
    pub fn for_each2_mut<A: Component, B: Component>(
        &mut self,
        mut f: impl FnMut(EntityKey, &mut A, &mut B),
    ) {
        assert_ne!(A::ID, B::ID, "for_each2_mut 的两个组件不能相同");
        self.invalidate_query_inputs(&[A::ID, B::ID]);
        for arch in self.archetypes.iter_mut() {
            apply2_mut_arch(arch, &mut f);
        }
    }

    /// 三组件可变查询；三个 ComponentId 必须互不相同。
    pub fn for_each3_mut<A: Component, B: Component, C: Component>(
        &mut self,
        mut f: impl FnMut(EntityKey, &mut A, &mut B, &mut C),
    ) {
        assert!(
            A::ID != B::ID && A::ID != C::ID && B::ID != C::ID,
            "for_each3_mut 的三个组件必须互不相同"
        );
        self.invalidate_query_inputs(&[A::ID, B::ID, C::ID]);
        for arch in self.archetypes.iter_mut() {
            apply3_mut_arch(arch, &mut f);
        }
    }

    /// 按原型分片，同一行永远只交给一个线程。
    pub fn par_for_each2_mut<A: Component, B: Component>(
        &mut self,
        threads: usize,
        f: impl Fn(EntityKey, &mut A, &mut B) + Sync,
    ) {
        assert_ne!(A::ID, B::ID, "par_for_each2_mut 的两个组件不能相同");
        self.invalidate_query_inputs(&[A::ID, B::ID]);
        self.for_each_archetype(threads, |arch| {
            apply2_mut_arch(arch, &mut |key, a, b| f(key, a, b));
        });
    }

    fn for_each_archetype(&mut self, threads: usize, f: impl Fn(&mut Archetype) + Sync) {
        if threads <= 1 || self.archetypes.len() <= 1 {
            self.archetypes.iter_mut().for_each(f);
            return;
        }
        let chunk_size = self.archetypes.len().div_ceil(threads);
        std::thread::scope(|scope| {
            for chunk in self.archetypes.chunks_mut(chunk_size) {
                let f = &f;
                scope.spawn(move || chunk.iter_mut().for_each(f));
            }
        });
    }

    /// 按原型排除角色，按行排除受求解器管理的刚体。只借出可写变换，
    /// 读取速度和运动学标记不会让刚体签名失效。
    pub fn for_each_velocity_target(
        &mut self,
        threads: usize,
        f: impl Fn(&mut Transform, &Velocity) + Sync,
    ) {
        use std::sync::atomic::{AtomicBool, Ordering};
        let touched = AtomicBool::new(false);
        self.for_each_archetype(threads, |arch| {
            if arch.entities.is_empty()
                || arch.columns.contains_key(&CharacterController::ID)
                || !arch.columns.contains_key(&Velocity::ID)
            {
                return;
            }
            // 同一次迭代拿到互不相交的引用，不移出列，也不必逐行查找实体。
            let (mut poses, mut speeds, mut bodies) = (None, None, None);
            for (&id, column) in arch.columns.iter_mut() {
                match id {
                    Transform::ID => poses = column.as_any_mut().downcast_mut::<Vec<Transform>>(),
                    Velocity::ID => speeds = column.as_any().downcast_ref::<Vec<Velocity>>(),
                    PhysicsBody::ID => bodies = column.as_any().downcast_ref::<Vec<PhysicsBody>>(),
                    _ => {}
                }
            }
            let (Some(poses), Some(speeds)) = (poses, speeds) else {
                return;
            };
            let mut wrote = false;
            for (row, (pose, speed)) in poses.iter_mut().zip(speeds).enumerate() {
                if bodies.is_some_and(|values| values[row].kind() != BodyKind::Kinematic) {
                    continue;
                }
                f(pose, speed);
                wrote = true;
            }
            if wrote {
                touched.store(true, Ordering::Relaxed);
            }
        });
        if touched.into_inner() {
            self.transform_dirty_all = true;
            self.invalidate_transform_cache();
        }
    }
}
