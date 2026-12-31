//! 大世界按地面 XZ 分区。场景、物理和绘制共享一个邻域，实体的亲子局部坐标不随原点改变。
use crate::{GlobalTransform, LightKind, Parent, Slope, Transform, World};
use serde::{Deserialize, Serialize};
use xgc_reflect::Component;

/// 单元边长，单位米。高度维持场景海拔，不随地面网格平移。
pub const CELL_METRES: f64 = 128.;

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize,
)]
#[serde(deny_unknown_fields)]
pub struct WorldCell {
    pub x: i32,
    pub z: i32,
}

impl WorldCell {
    pub const ZERO: Self = Self { x: 0, z: 0 };

    /// 本单元原点在另一坐标系下的位置。先求整数差，避免绝对位置先转为单精度。
    pub fn relative_to(self, origin: Self) -> [f64; 3] {
        let axis = |a: i32, b: i32| (i64::from(a) - i64::from(b)) as f64 * CELL_METRES;
        [axis(self.x, origin.x), 0., axis(self.z, origin.z)]
    }
}

/// 跨区持久点，X、Z 在 [0,128) 内，Y 为海拔。只能通过检查后构造。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "PointData")]
pub struct WorldPoint {
    cell: WorldCell,
    offset: [f64; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PointData {
    cell: WorldCell,
    offset: [f64; 3],
}

impl TryFrom<PointData> for WorldPoint {
    type Error = String;
    fn try_from(data: PointData) -> Result<Self, String> {
        for axis in [0, 2] {
            if !(0.0..CELL_METRES).contains(&data.offset[axis]) {
                return Err("分区偏移不在半开区间内".into());
            }
        }
        Self::new(data.cell, data.offset)
    }
}

impl WorldPoint {
    /// 允许局部运动越过任意多个单元。静默饱和会把世界边界之外的对象叠到同一位置。
    pub fn new(mut cell: WorldCell, mut offset: [f64; 3]) -> Result<Self, String> {
        if !offset.iter().all(|v| v.is_finite()) || offset[1].abs() > f32::MAX as f64 {
            return Err("世界位置超出有限范围".into());
        }
        for (coord, axis) in [(&mut cell.x, 0), (&mut cell.z, 2)] {
            let value = offset[axis];
            let carry = (value / CELL_METRES).floor();
            let mut local = value - carry * CELL_METRES;
            let mut index = f64::from(*coord) + carry;
            // 负的极小量可能舍入到右端点，右端点只能由相邻单元表示。
            if local >= CELL_METRES {
                local = 0.;
                index += 1.;
            }
            if index < f64::from(i32::MIN) || index > f64::from(i32::MAX) {
                return Err("世界分区编号越界".into());
            }
            *coord = index as i32;
            offset[axis] = if local <= 0. { 0. } else { local };
        }
        Ok(Self { cell, offset })
    }

    pub fn cell(self) -> WorldCell {
        self.cell
    }
    pub fn offset(self) -> [f64; 3] {
        self.offset
    }

    pub fn translated(self, delta: [f64; 3]) -> Result<Self, String> {
        Self::new(
            self.cell,
            std::array::from_fn(|i| self.offset[i] + delta[i]),
        )
    }

    pub fn relative_to(self, origin: WorldCell) -> [f64; 3] {
        let shift = self.cell.relative_to(origin);
        std::array::from_fn(|i| self.offset[i] + shift[i])
    }

    /// 材质、特效和相机计算相对距离时不经过单精度绝对值。
    pub fn difference(self, other: Self) -> [f64; 3] {
        let delta = self.cell.relative_to(other.cell);
        std::array::from_fn(|i| delta[i] + (self.offset[i] - other.offset[i]))
    }
}

impl World {
    /// 新建以指定单元为原点的驻留世界，初始实体位置均相对该原点。
    pub fn new_in_cell(origin: WorldCell) -> Self {
        let mut world = Self::new();
        world.origin = origin;
        world
    }
    pub fn origin(&self) -> WorldCell {
        self.origin
    }
    pub fn world_point(&self, position: [f32; 3]) -> Result<WorldPoint, String> {
        WorldPoint::new(self.origin, position.map(f64::from))
    }

    /// 固定步后端的坐标平移部分。已启动的世界须通过 Simulation 或 ScriptedRunner 同步求解器与粒子。
    pub fn rebase_coordinates(&mut self, next: WorldCell) -> [f32; 3] {
        let shift = self.origin.relative_to(next).map(|v| v as f32);
        if self.origin == next {
            return shift;
        }
        let move_point = |p: &mut [f32; 3]| {
            p[0] += shift[0];
            p[2] += shift[2];
        };
        self.transform_dirty_all = true;
        self.invalidate_transform_cache();
        // 层级系统把父实体缺失或缺 GlobalTransform 的节点当作根。否则下一步会把它拉回旧位置。
        let mut detached = Vec::new();
        self.for_each::<Parent>(|key, parent| {
            if !self
                .key(parent.entity)
                .is_some_and(|p| self.has::<GlobalTransform>(p))
            {
                detached.push(key);
            }
        });
        for key in detached {
            if let Some(root) = self.get_mut::<Transform>(key) {
                move_point(&mut root.position);
            }
        }
        for arch in self.archetypes.iter_mut() {
            if !arch.columns.contains_key(&Parent::ID) {
                if let Some(roots) = arch.columns.component_slice_mut::<Transform>() {
                    for root in roots {
                        move_point(&mut root.position);
                    }
                }
            }
            if let Some(globals) = arch.columns.component_slice_mut::<GlobalTransform>() {
                for global in globals {
                    move_point(&mut global.position);
                }
            }
            // 可写借用会使非变换列版本失效。普通网格不能因为探测不存在的坡面而重建绘制列表。
            if arch.columns.contains_key(&Slope::ID) {
                let slopes = arch
                    .columns
                    .component_slice_mut::<Slope>()
                    .expect("内置坡面列");
                for slope in slopes {
                    move_point(&mut slope.origin);
                }
            }
        }
        for light in &mut self.environment.lights {
            if light.kind == LightKind::Point {
                move_point(&mut light.position);
            }
        }
        for restore in &mut self.body_restores {
            move_point(&mut restore.transform.position);
        }
        self.origin = next;
        shift
    }
}
