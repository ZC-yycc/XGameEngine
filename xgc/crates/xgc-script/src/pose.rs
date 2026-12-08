//! 宿主和 Lua 帧内视图共用的父链点变换；不读派生的 GlobalTransform 列。

use xgc_base::EntityId;
use xgc_world::{to_local_position, to_world_delta, GlobalTransform, Parent, Transform, World};

/// 读取当前世界点。实体不存在返回 `None`，已有实体没有局部变换则返回零。
/// `scratch` 由宿主持有并跨调用复用，只在需要遍历父链时覆盖。
pub fn world_position(
    world: &World,
    id: EntityId,
    scratch: &mut Vec<GlobalTransform>,
) -> Option<[f32; 3]> {
    let key = world.key(id)?;
    let Some(local) = world.get::<Transform>(key) else {
        return Some([0.0; 3]);
    };
    let Some(parent) = world.get::<Parent>(key) else {
        return Some(local.position);
    };
    Some(world_point(
        local.position,
        world_parents(world, parent.entity, scratch),
    ))
}

/// 由当前父链把世界点换到局部空间。没有可用父链、父链成环或不可逆时沿用输入点。
/// `scratch` 可与 [`world_position`] 共用。
pub fn local_position(
    world: &World,
    id: EntityId,
    world_point: [f32; 3],
    scratch: &mut Vec<GlobalTransform>,
) -> [f32; 3] {
    let Some(parent) = world.key(id).and_then(|key| world.get::<Parent>(key)) else {
        return world_point;
    };
    local_point(world_point, world_parents(world, parent.entity, scratch))
}

fn world_parents<'a>(
    world: &World,
    id: EntityId,
    scratch: &'a mut Vec<GlobalTransform>,
) -> &'a [GlobalTransform] {
    collect_parents(scratch, id, |id| {
        let key = world.key(id)?;
        let pose = GlobalTransform::from_local(world.get::<Transform>(key)?);
        Some((pose, world.get::<Parent>(key).map(|parent| parent.entity)))
    })
}

pub(crate) fn world_point(local: [f32; 3], parents: &[GlobalTransform]) -> [f32; 3] {
    // 逐级作用于点，祖先的非均匀缩放不会被压成一个 TRS 后丢掉剪切项。
    parents.iter().fold(local, |point, parent| {
        let offset = to_world_delta(parent, point);
        std::array::from_fn(|axis| parent.position[axis] + offset[axis])
    })
}

pub(crate) fn local_point(world: [f32; 3], parents: &[GlobalTransform]) -> [f32; 3] {
    // 和旧端的世界点逆变换同样处理奇异父链。用 f64 做判据，避免中间缩放的 f32 溢出。
    let determinant: f64 = parents
        .iter()
        .flat_map(|pose| pose.scale)
        .map(f64::from)
        .product();
    if !determinant.is_finite() || determinant.abs() <= 1e-12 {
        return world;
    }
    parents
        .iter()
        .rev()
        .fold(world, |point, parent| to_local_position(parent, point))
}

pub(crate) fn collect_parents(
    scratch: &mut Vec<GlobalTransform>,
    mut id: EntityId,
    lookup: impl Fn(EntityId) -> Option<(GlobalTransform, Option<EntityId>)>,
) -> &[GlobalTransform] {
    scratch.clear();
    // Brent 判环复用正在遍历的父链，遇到小环时无需按世界大小扩展缓冲。
    let mut checkpoint = id;
    let mut span = 1_usize;
    let mut hops = 0;
    while let Some((pose, next)) = lookup(id) {
        scratch.push(pose);
        let Some(parent) = next else {
            break;
        };
        if parent == checkpoint {
            // 环上没有世界基准，沿用调用目标的局部坐标。
            scratch.clear();
            break;
        }
        hops += 1;
        if hops == span {
            checkpoint = parent;
            span = span.saturating_mul(2);
            hops = 0;
        }
        id = parent;
    }
    scratch
}
