//! 存档（`SaveGame`）的纯数据模型与体检规则。
//!
//! # 为什么模型和落盘分属两个 crate
//!
//! `xgc-script` 只依赖 `xgc-asset` / `xgc-base` / `xgc-world`，不依赖 `xgc-store`
//! （依赖方向由 xtask 守住）。脚本 API 要读写全局变量和每实体变量，宿主又要用
//! 同一份模型生成 / 套用存档，所以变量表、实体状态和体检规则放在这里；路径归一、
//! RON 读写和原子替换放在 `xgc-store::savegame`。两边共享同一个 `SaveGame` 定义，
//! 不复制字段，也不做双读双写。
//!
//! # 存档边界
//!
//! 存：世界原点、每个实体的**局部变换**、动态刚体的**线速度 / 角速度**、全局变量与每实体变量。
//! 已登记的分区额外存改动、移区与删除身份。原始组件来自校验过的文件。
//! 不存：运行时新生成的实体与非分区实体的销毁、脚本内部 `state_*` 表、时钟（`game_time`
//! 只作展示，读档不恢复时钟 —— 倒改时钟会打乱固定步与动画相位）。

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use xgc_base::EntityId;

/// 存档格式版本。读档时必须相等：存档是玩家数据，宁可报错让人看见也不静默迁就。
pub const SAVE_FORMAT_VERSION: u32 = 3;

/// 一个存档值：只有数字 / 布尔 / 文本三种标量。
///
/// 表、函数、实体引用都不收 —— 存档要能被人类读懂、被工具链检查。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SaveValue {
    Number(f64),
    Bool(bool),
    Text(String),
}

impl SaveValue {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(v) => Some(v),
            _ => None,
        }
    }

    /// `NaN` / `inf` 不许进存档：读回来会让物理与渲染出怪。
    pub fn is_finite(&self) -> bool {
        match self {
            Self::Number(v) => v.is_finite(),
            _ => true,
        }
    }
}

impl From<f64> for SaveValue {
    fn from(v: f64) -> Self {
        Self::Number(v)
    }
}

impl From<f32> for SaveValue {
    fn from(v: f32) -> Self {
        Self::Number(v as f64)
    }
}

impl From<bool> for SaveValue {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}

impl From<&str> for SaveValue {
    fn from(v: &str) -> Self {
        Self::Text(v.to_owned())
    }
}

impl From<String> for SaveValue {
    fn from(v: String) -> Self {
        Self::Text(v)
    }
}

/// 单个实体的存档状态。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityState {
    /// 实体 ID（`EntityId::raw()`）；只在同一份场景内稳定，因此跨场景读档先切场景。
    pub id: u64,
    pub position: [f32; 3],
    /// 局部旋转（四元数 `x, y, z, w`）。
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    /// 零速度不写盘，老存档与静态实体的文本更干净，且同状态两次存档逐字节相同。
    #[serde(default, skip_serializing_if = "is_zero3")]
    pub linear_velocity: [f32; 3],
    #[serde(default, skip_serializing_if = "is_zero3")]
    pub angular_velocity: [f32; 3],
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vars: BTreeMap<String, SaveValue>,
}

fn is_zero3(v: &[f32; 3]) -> bool {
    v.iter().all(|c| *c == 0.0)
}

/// 分区根的位置相对其所属单元，子节点的位置仍相对父节点。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellState {
    pub cell: crate::WorldCell,
    pub entity: EntityState,
}

/// 只保留偏离分区原文的进度。目录指纹不含安装路径。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellSave {
    pub catalog: String,
    pub resident: Vec<crate::WorldCell>,
    pub removed: Vec<u64>,
    pub changed: Vec<CellState>,
}

/// 一份存档。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveGame {
    pub format_version: u32,
    /// 根节点的 position 相对此单元，子节点仍相对父节点。没有此字段无法确定存档位置。
    pub origin: crate::WorldCell,
    pub cells: CellSave,
    /// 存档时的场景（项目相对路径；空 = 宿主没告诉运行时）。
    ///
    /// 读档时若场景不同，宿主先切场景再套状态，所以主菜单里也能直接读档回关卡。
    #[serde(default)]
    pub scene: String,
    /// 存档时的累计游戏时间（秒）。只作展示，读档不恢复时钟。
    #[serde(default)]
    pub game_time: f32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vars: BTreeMap<String, SaveValue>,
    /// 实体状态，按 ID 升序（写盘前排序 ⇒ 同状态逐字节相同）。
    #[serde(default)]
    pub entities: Vec<EntityState>,
}

impl Default for SaveGame {
    fn default() -> Self {
        Self {
            format_version: SAVE_FORMAT_VERSION,
            origin: crate::WorldCell::ZERO,
            cells: CellSave::default(),
            scene: String::new(),
            game_time: 0.0,
            vars: BTreeMap::new(),
            entities: Vec::new(),
        }
    }
}

impl SaveGame {
    pub fn new() -> Self {
        Self::default()
    }

    /// 按 ID 排序并在读写边界做体检。
    ///
    /// 旋转只要求接近单位四元数（容差 1e-3）：存档是浮点，不该要求逐位相等；
    /// 但明显坏掉的值必须拒绝，否则实体会被静默缩放成错误尺寸。
    pub fn validated(&mut self) -> Result<(), Vec<String>> {
        let mut defects = Vec::new();
        if self.format_version != SAVE_FORMAT_VERSION {
            defects.push(format!(
                "format_version {} != {SAVE_FORMAT_VERSION}",
                self.format_version
            ));
        }
        let cells = &mut self.cells;
        cells.resident.sort_unstable();
        cells.removed.sort_unstable();
        cells.changed.sort_unstable_by_key(|c| c.entity.id);
        if cells.catalog.is_empty() {
            if !cells.resident.is_empty() || !cells.removed.is_empty() || !cells.changed.is_empty()
            {
                defects.push("分区进度缺少目录指纹".into());
            }
        } else if cells.catalog.len() != 64 || !cells.catalog.bytes().all(|b| b.is_ascii_hexdigit())
        {
            defects.push("分区目录指纹无效".into());
        }
        if cells.resident.windows(2).any(|p| p[0] == p[1]) {
            defects.push("分区驻留坐标重复".into());
        }
        let mut ids = std::collections::HashSet::new();
        for &id in &cells.removed {
            if !ids.insert(id) {
                defects.push(format!("分区删除身份重复 {id}"));
            }
        }
        for e in self
            .entities
            .iter()
            .chain(cells.changed.iter().map(|c| &c.entity))
        {
            if !ids.insert(e.id) {
                defects.push(format!("存档实体身份重复 {}", e.id));
            }
            if !e.position.iter().all(|c| c.is_finite())
                || !e.scale.iter().all(|c| c.is_finite())
                || !e.rotation.iter().all(|c| c.is_finite())
                || !e.linear_velocity.iter().all(|c| c.is_finite())
                || !e.angular_velocity.iter().all(|c| c.is_finite())
            {
                defects.push(format!("entity {} has non-finite transform", e.id));
            }
            let [x, y, z, w] = e.rotation;
            let norm2 = x * x + y * y + z * z + w * w;
            if (norm2 - 1.0).abs() > 1e-3 {
                defects.push(format!(
                    "entity {} rotation is not unit (|q|^2 = {norm2})",
                    e.id
                ));
            }
            for (k, v) in &e.vars {
                if !v.is_finite() {
                    defects.push(format!("entity {} var '{k}' is not finite", e.id));
                }
            }
        }
        for (k, v) in &self.vars {
            if !v.is_finite() {
                defects.push(format!("var '{k}' is not finite"));
            }
        }
        if !defects.is_empty() {
            return Err(defects);
        }
        self.entities.sort_by_key(|e| e.id);
        Ok(())
    }

    pub fn entity(&self, id: EntityId) -> Option<&EntityState> {
        self.entities
            .iter()
            .chain(self.cells.changed.iter().map(|c| &c.entity))
            .find(|e| e.id == id.raw())
    }
}

/// 运行时持有的变量表（脚本 `save_set` / `entity_save_set` 写进来的）。
///
/// 档是一次快照，变量表是活状态：存档时摊进快照，读档时替换回来。它们不放进
/// `Entity`，因为这是玩法层数据，塞进去会让场景文件长出作者没写过的字段，
/// 也会把“关卡长什么样”和“这一局玩到哪”混在一起。
#[derive(Debug, Clone, Default)]
pub struct SaveVars {
    /// 全局变量跨场景保留（与脚本全局变量同款语义：切关不清）。
    pub global: BTreeMap<String, SaveValue>,
    /// 每实体变量是实体绑定态：切场景、实体销毁时清；ID 只在单个文件内唯一。
    pub per_entity: HashMap<EntityId, BTreeMap<String, SaveValue>>,
}

impl SaveVars {
    pub fn set_global(&mut self, key: impl Into<String>, value: SaveValue) -> bool {
        if !value.is_finite() {
            return false;
        }
        self.global.insert(key.into(), value);
        true
    }

    pub fn global(&self, key: &str) -> Option<&SaveValue> {
        self.global.get(key)
    }

    pub fn remove_global(&mut self, key: &str) -> bool {
        self.global.remove(key).is_some()
    }

    /// 实体不在场景里也照记：读档找不回实体时按存档悬空 ID 同类处理（跳过并计数）。
    pub fn set_entity(&mut self, id: EntityId, key: impl Into<String>, value: SaveValue) -> bool {
        if !value.is_finite() {
            return false;
        }
        self.per_entity
            .entry(id)
            .or_default()
            .insert(key.into(), value);
        true
    }

    pub fn entity(&self, id: EntityId, key: &str) -> Option<&SaveValue> {
        self.per_entity.get(&id).and_then(|m| m.get(key))
    }

    /// 清掉某个实体的全部变量（实体销毁 / 被删除时调）。
    pub fn clear_entity(&mut self, id: EntityId) {
        self.per_entity.remove(&id);
    }

    /// 清掉所有实体变量（切场景时调：ID 只在单个文件内唯一，留着必然串味）。
    pub fn clear_entities(&mut self) {
        self.per_entity.clear();
    }

    pub fn write_into(&self, save: &mut SaveGame) {
        save.vars = self.global.clone();
        for e in save
            .entities
            .iter_mut()
            .chain(save.cells.changed.iter_mut().map(|c| &mut c.entity))
        {
            if let Some(vars) = self.per_entity.get(&EntityId::from_raw(e.id)) {
                e.vars = vars.clone();
            }
        }
    }

    /// 替换而不是合并：读档是回到那一刻，合并会把存档之后新写的键留下来。
    pub fn read_from(&mut self, save: &SaveGame) {
        self.global = save.vars.clone();
        self.per_entity.clear();
        for e in save
            .entities
            .iter()
            .chain(save.cells.changed.iter().map(|c| &c.entity))
        {
            if e.vars.is_empty() {
                continue;
            }
            self.per_entity
                .insert(EntityId::from_raw(e.id), e.vars.clone());
        }
    }
}

/// 一次读档套用的统计，宿主日志用。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SaveApplyReport {
    /// 成功套用状态的实体数。
    pub applied: usize,
    /// 存档里有、当前场景里找不到而跳过的实体数。
    pub missing: usize,
    /// 读档过程是否切换了场景。
    pub scene_switched: bool,
}
