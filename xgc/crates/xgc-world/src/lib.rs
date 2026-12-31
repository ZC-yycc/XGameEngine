//! XGame Core 的世界：archetype 列式存储 + 生成 / 回收 + 查询。
#![deny(unsafe_code)]
use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;
use xgc_base::{layer::CollisionMasks, EntityId, EntityKey};
mod actions;
mod animation_components;
mod animation_events;
mod attachment;
mod body_state;
mod cells;
mod character_components;
mod collision;
mod columns;
mod command;
mod components;
mod coordinates;
mod data;
mod environment;
mod f32_column;
mod field_edit;
mod gameplay_components;
mod hash;
mod journal;
mod layer_components;
mod lod_components;
mod method_view;
mod methods;
mod particle_components;
mod parts;
mod physics_commands;
mod physics_components;
mod prefab_components;
mod prefab_ops;
mod query;
mod raycast;
mod registry;
mod render_components;
mod root_motion;
mod savegame;
mod skeleton_components;
mod slope_components;
mod snapshot;
mod state_machine_components;
mod transform_cache;
mod transform_plan;
mod ui_components;
mod ui_layout;
mod validate;
pub use actions::{Actions, MethodAction};
pub use animation_components::Animator;
pub use animation_events::{AnimEvent, FiredAnimEvent};
pub use attachment::AttachmentStamp;
pub use body_state::{BodyMotionHandle, BodyMotionProvider, BodyMotionState, BodyRestore};
pub use cells::{CellExchange, CellPose, PreparedCell, WorldInstance};
pub use character_components::{
    CharacterController, HEIGHT_DEFAULT, HEIGHT_MAX, RADIUS_DEFAULT, RADIUS_MAX, RADIUS_MIN,
    SKIN_WIDTH_DEFAULT, SKIN_WIDTH_MAX, SKIN_WIDTH_MIN, SLOPE_LIMIT_DEFAULT, SLOPE_LIMIT_MAX,
    SNAP_TO_GROUND_DEFAULT, SNAP_TO_GROUND_MAX, STEP_OFFSET_DEFAULT,
};
pub use collision::CollisionEvent;
pub use command::{Applied, Command, Plan};
pub use components::{
    CollisionLayer, GlobalTransform, Name, Parent, StreamingSource, Transform, Velocity,
};
pub use coordinates::{WorldCell, WorldPoint, CELL_METRES};
use data::ComponentFactory;
pub use data::{ComponentData, EntityData, WorldData};
pub use environment::{LightKind, SceneEnvironment, SceneLight};
pub use field_edit::{BatchVec3Axis, BatchVec3Formula};
pub use gameplay_components::{
    audio_volume, AudioBus, AudioCommand, AudioGain, AudioListener, AudioMixer, AudioSource,
    ListenerPose, PlaySound, Script,
};
pub use journal::{Journal, TxRecord};
pub use layer_components::{AnimLayer, AnimationLayers, LayerMode};
pub use lod_components::{LodGroup, LodLevel};
pub use method_view::MethodView;
pub use methods::{evaluate_method, MethodCall};
pub use particle_components::{
    EmissionShape, ParticleBlend, ParticleConfig, ParticleEmitter, ParticleQuad,
    MAX_PARTICLES_LIMIT,
};
pub use parts::WriteSet;
pub use physics_commands::{PhysicsInput, DEFAULT_GRAVITY};
pub use physics_components::{BodyKind, BodyShape, PhysicsBody};
pub use prefab_components::PrefabInstance;
pub use prefab_ops::{
    apply_prefab_overrides, detach_prefab_sources, instantiate_prefab, instantiate_prefab_with_ids,
    plan_prefab_apply, remap_parent, revert_prefab, revert_prefab_with_ids, PrefabApplyPlan,
    PrefabAttachment, PrefabFieldOverride, SceneBranch,
};
pub use raycast::{RaycastHandle, RaycastHit, RaycastProvider, RaycastQuery};
pub use registry::{builtin_registry, ProjectComponents};
pub use render_components::{Camera, Material, MeshRenderer, Morph};
pub use root_motion::{
    filter_axes, root_motion_delta, to_local_position, to_world_delta, CubicSplineSegment,
    MotionFade, MotionSpan, RootMotion, RootMotionClip, RootMotionLibrary, RootMotionNodeTrack,
    RootMotionSet, RootMotionTrack, ROOT_MOTION_AXES_DEFAULT,
};
pub use savegame::{
    CellSave, CellState, EntityState, SaveApplyReport, SaveGame, SaveValue, SaveVars,
    SAVE_FORMAT_VERSION,
};
pub use skeleton_components::{Bone, Skeleton, SkeletonPose};
pub use slope_components::Slope;
pub use snapshot::{EntitySnapshot, WorldSnapshot};
pub use state_machine_components::{
    AnimationState, StateDef, StateMachine, TransitionCondition, TransitionDef,
};
pub use transform_plan::{plan_transform, TransformIntent, WorldRotation};
use ui_components::HostUiState;
pub use ui_components::{HostUiInput, UiElement, UiInput, UiInteraction, UiLayout, UiPointerEdge};
pub use ui_layout::UiLayoutTree;
pub use xgc_reflect::{
    AssetKind, Component, ComponentId, FieldPath, FieldSchema, MethodAccess, MethodSchema,
    Registry, Value,
};
/// 列：任意组件的连续存储；crate 内部接口，公开但不承诺稳定性。
#[doc(hidden)]
pub trait Column: Any + Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// 从持久字段直接追加一行。待构造的列仅在整批校验成功后才会对外可见。
    fn push_fields(&mut self, fields: &[(String, Value)]) -> Result<(), String>;
    fn swap_remove(&mut self, index: usize);
    /// 行号按交换删除时的顺序记录，不能再排序或去重。
    fn swap_remove_rows(&mut self, rows: &[usize]) {
        for &row in rows {
            self.swap_remove(row);
        }
    }
    fn get_field(&self, row: usize, field: &str) -> Option<Value>;
    fn hash_field_into(&self, row: usize, field: &str, hash: &mut u64);
    fn set_field(&mut self, row: usize, field: &str, value: &Value) -> Result<(), String>;
    fn validate_field(&self, row: usize, field: &str, value: &Value) -> Result<(), String>;
    fn field_names(&self) -> Vec<&str>;
    fn script_methods(&self) -> Option<(&'static str, Vec<&'static MethodSchema>)> {
        None
    }
    fn call_method(
        &self,
        _row: usize,
        _entity: EntityId,
        _name: &str,
        _args: &[Value],
        _access: MethodAccess,
    ) -> Result<MethodCall, String> {
        Err("No reflected method on this component".into())
    }
    /// 只给 `state_hash` 用的字段名：作者数据字段可以在这里排除。
    fn state_field_names(&self) -> Vec<&'static str>;
    fn f32_schema(&self) -> Option<&Arc<xgc_reflect::ComponentSchema>> {
        None
    }
    fn clone_box(&self) -> Box<dyn Column>;
    fn empty_like(&self) -> Box<dyn Column>;
    fn push_from(&mut self, source: &dyn Column, row: usize);
    /// 接管同一组件类型的整列，源列随后为空。调用者在任何修改前核对类型和项目 schema。
    fn append_column(&mut self, source: &mut dyn Column);
}

impl<T: Component> Column for Vec<T> {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn len(&self) -> usize {
        Vec::len(self)
    }

    fn push_fields(&mut self, fields: &[(String, Value)]) -> Result<(), String> {
        let mut value = T::default_value();
        // 属性可以设置关联标志，必须保持原字段写入顺序。
        for (field, field_value) in fields {
            value
                .set_field(field, field_value)
                .map_err(|message| format!("{}: {message}", T::NAME))?;
        }
        self.push(value);
        Ok(())
    }

    fn swap_remove(&mut self, index: usize) {
        Vec::swap_remove(self, index);
    }

    fn call_method(
        &self,
        row: usize,
        entity: EntityId,
        name: &str,
        args: &[Value],
        access: MethodAccess,
    ) -> Result<MethodCall, String> {
        evaluate_method(&self[row], entity, name, args, access)
    }

    fn get_field(&self, row: usize, field: &str) -> Option<Value> {
        self.get(row)?.get_field(field)
    }

    fn hash_field_into(&self, row: usize, field: &str, hash: &mut u64) {
        if let Some(item) = self.get(row) {
            item.hash_field_into(field, hash);
        }
    }

    fn set_field(&mut self, row: usize, field: &str, value: &Value) -> Result<(), String> {
        let values = self
            .as_any_mut()
            .downcast_mut::<Vec<T>>()
            .ok_or_else(|| format!("{} 列类型不一致", T::NAME))?;
        let item = values
            .get_mut(row)
            .ok_or_else(|| format!("{} 行号越界：{row}", T::NAME))?;
        item.set_field(field, value)
    }

    fn validate_field(&self, row: usize, field: &str, value: &Value) -> Result<(), String> {
        let values = self
            .as_any()
            .downcast_ref::<Vec<T>>()
            .ok_or_else(|| format!("{} 列类型不一致", T::NAME))?;
        let item = values
            .get(row)
            .ok_or_else(|| format!("{} 行号越界：{row}", T::NAME))?;
        item.validate_field(field, value)
    }

    fn script_methods(&self) -> Option<(&'static str, Vec<&'static MethodSchema>)> {
        let methods: Vec<_> = T::methods()
            .iter()
            .map(|m| &m.schema)
            .filter(|m| m.allows(MethodAccess::Script))
            .collect();
        (!methods.is_empty()).then_some((T::NAME, methods))
    }
    fn field_names(&self) -> Vec<&str> {
        T::fields().into_iter().map(|field| field.name).collect()
    }

    fn state_field_names(&self) -> Vec<&'static str> {
        T::state_fields()
            .into_iter()
            .map(|field| field.name)
            .collect()
    }

    fn clone_box(&self) -> Box<dyn Column> {
        Box::new(self.clone())
    }

    fn empty_like(&self) -> Box<dyn Column> {
        Box::new(Vec::<T>::new())
    }

    fn append_column(&mut self, source: &mut dyn Column) {
        self.append(
            source
                .as_any_mut()
                .downcast_mut::<Self>()
                .expect("分区列类型已检查"),
        );
    }

    fn push_from(&mut self, source: &dyn Column, row: usize) {
        let values = source
            .as_any()
            .downcast_ref::<Vec<T>>()
            .expect("组件快照的列类型不一致");
        let value = values.get(row).expect("组件快照行号越界").clone();
        self.push(value);
    }
}

pub use columns::ColumnMap;

struct Archetype {
    entities: Vec<EntityKey>,
    columns: columns::Columns,
    /// 列按组件 ID 升序排列，状态哈希所需的字段声明序每个原型只计算一次。
    hash_layout: std::sync::OnceLock<Vec<(ComponentId, hash::HashFields)>>,
}

impl Archetype {
    fn new() -> Self {
        Self {
            entities: Vec::new(),
            columns: columns::Columns::new(ColumnMap::new()),
            hash_layout: std::sync::OnceLock::new(),
        }
    }
}

/// 一次 spawn 携带的组件集合。用元组表达，避免运行期反射开销。
pub trait Bundle {
    fn component_ids() -> Vec<ComponentId>;
    fn insert_into(self, columns: &mut ColumnMap);
}

fn push<T: Component>(columns: &mut ColumnMap, value: T) {
    let column = columns
        .entry(T::ID)
        .or_insert_with(|| Box::new(Vec::<T>::new()));
    let typed = column
        .as_any_mut()
        .downcast_mut::<Vec<T>>()
        .expect("组件 ID 与列类型不一致");
    typed.push(value);
}

impl Bundle for () {
    fn component_ids() -> Vec<ComponentId> {
        Vec::new()
    }

    fn insert_into(self, _columns: &mut ColumnMap) {}
}

impl<T: Component> Bundle for (T,) {
    fn component_ids() -> Vec<ComponentId> {
        vec![T::ID]
    }

    fn insert_into(self, columns: &mut ColumnMap) {
        push(columns, self.0);
    }
}

impl<A: Component, B: Component> Bundle for (A, B) {
    fn component_ids() -> Vec<ComponentId> {
        vec![A::ID, B::ID]
    }

    fn insert_into(self, columns: &mut ColumnMap) {
        push(columns, self.0);
        push(columns, self.1);
    }
}

impl<A: Component, B: Component, C: Component> Bundle for (A, B, C) {
    fn component_ids() -> Vec<ComponentId> {
        vec![A::ID, B::ID, C::ID]
    }

    fn insert_into(self, columns: &mut ColumnMap) {
        push(columns, self.0);
        push(columns, self.1);
        push(columns, self.2);
    }
}

impl<A: Component, B: Component, C: Component, D: Component> Bundle for (A, B, C, D) {
    fn component_ids() -> Vec<ComponentId> {
        vec![A::ID, B::ID, C::ID, D::ID]
    }

    fn insert_into(self, columns: &mut ColumnMap) {
        push(columns, self.0);
        push(columns, self.1);
        push(columns, self.2);
        push(columns, self.3);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct EntityMeta {
    id: EntityId,
    generation: u32,
    alive: bool,
    /// 类型化可变访问 / 字段写入已触碰局部 Transform；下次层级收集按 key 增量刷新。
    transform_dirty: bool,
    archetype: u32,
    row: u32,
    revision: u64,
}

/// 世界：唯一写者，实体 / archetype / 列都在这里。
pub struct World {
    instance: WorldInstance,
    origin: WorldCell,
    metas: Vec<EntityMeta>,
    free: Vec<u32>,
    by_id: HashMap<EntityId, EntityKey>,
    archetypes: hash::Archetypes,
    archetype_index: HashMap<Vec<ComponentId>, u32>,
    factories: HashMap<ComponentId, ComponentFactory>,
    attachments: Option<Box<attachment::Attachments>>,
    next_id: u64,
    revision: u64,
    /// 层级输入（实体行集合、key、Parent）变更计数。类型化可变访问不推进 revision，
    /// 但会改写 Parent；层级系统据此在稳态跳过整表拓扑读取。
    hierarchy_epoch: u64,
    /// 无父链时的修订号写入顺序与列版本。随世界持有，切换世界不能复用另一组句柄。
    roots: query::RootTransforms,
    /// Script 组件集合或挂载路径的变更计数。批脚本稳态用它跳过每帧的挂载扫描。
    script_epoch: u64,
    /// 局部 Transform 可能被改写的实体 key（`get_mut` / 反射写入逐个登记）。
    transform_dirty_keys: Vec<EntityKey>,
    /// 整列级可变访问（遍历 / 查询 / 并行写视图）要求全量重读局部变换。
    transform_dirty_all: bool,
    /// `Transform` 字段分列读缓存；代际与列内容分开存，锁只在重建或取 `Arc` 时持有。
    transform_cache_generation: u64,
    transform_cache: std::sync::Mutex<Arc<transform_cache::TransformCache>>,
    /// 场景级环境（光 / 环境光）：不是实体，跟着世界一起存取。
    environment: SceneEnvironment,
    /// 项目清单的碰撞掩码，随运行会话配置，快照只记录实体所属层。
    collision_masks: CollisionMasks,
    /// 本帧碰撞事件（瞬态；不进 `WorldData` / `state_hash` / 快照）。
    collision_events: Vec<CollisionEvent>,
    /// 本步命中的动画事件（瞬态；`step_with` 每步开头清空）。
    animation_events: Vec<FiredAnimEvent>,
    body_velocities: Vec<(EntityId, EntityKey, [f32; 3])>,
    physics_inputs: Vec<(EntityId, EntityKey, PhysicsInput)>,
    character_moves: Vec<(EntityId, EntityKey, [f32; 3])>,
    /// 脚本可改的会话重力；不是实体组件，快照与 WorldData 都不保存它。
    physics_gravity: [f32; 3],
    /// 宿主设备状态属于当前播放会话，不参与场景序列化或哈希。
    host_ui_input: Option<HostUiState>,
    /// 当前物理后端的只读射线句柄（瞬态）；宿主阶段查询，恢复世界时清空。
    raycast_handle: RaycastHandle,
    /// 当前物理后端的运动状态只读句柄（瞬态）；恢复世界时清空。
    body_motion_handle: BodyMotionHandle,
    /// 读档后的刚体恢复队列；下一物理步求解前消费，恢复世界时清空。
    body_restores: Vec<BodyRestore>,
    /// 直接借用 `PhysicsBody` 后的变更代际；物理建体缓存用它跳过稳态全量探针。
    physics_body_epoch: u64,
    /// 物理后端标记的睡眠刚体句柄，纯瞬态，按 `EntityKey` 排序供系统二分查询。
    physics_sleeping: Vec<EntityKey>,
    /// 批量 vec3 写入复用的实体定位暂存。批脚本每帧都会按持久 ID 找到同一组实体，
    /// 这里保留一次解析结果，避免校验、写入和脏登记分别重复查哈希表。
    batch_meta_scratch: Vec<(EntityKey, u32, u32)>,
    batch_meta_members: Vec<EntityId>,
    batch_meta_epochs: Option<(u64, u64)>,
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

impl World {
    pub fn new() -> Self {
        let mut world = Self {
            instance: WorldInstance::new(),
            origin: WorldCell::ZERO,
            metas: Vec::new(),
            free: Vec::new(),
            by_id: HashMap::new(),
            archetypes: hash::Archetypes::default(),
            archetype_index: HashMap::new(),
            factories: HashMap::new(),
            attachments: None,
            next_id: 0,
            revision: 0,
            hierarchy_epoch: 0,
            roots: query::RootTransforms::default(),
            script_epoch: 0,
            transform_dirty_keys: Vec::new(),
            transform_dirty_all: false,
            transform_cache_generation: 0,
            transform_cache: std::sync::Mutex::new(Arc::new(
                transform_cache::TransformCache::empty(),
            )),
            environment: SceneEnvironment::default(),
            collision_masks: CollisionMasks::default(),
            collision_events: Vec::new(),
            animation_events: Vec::new(),
            body_velocities: Vec::new(),
            physics_inputs: Vec::new(),
            character_moves: Vec::new(),
            physics_gravity: DEFAULT_GRAVITY,
            host_ui_input: None,
            raycast_handle: RaycastHandle::default(),
            body_motion_handle: BodyMotionHandle::default(),
            body_restores: Vec::new(),
            physics_body_epoch: 0,
            physics_sleeping: Vec::new(),
            batch_meta_scratch: Vec::new(),
            batch_meta_members: Vec::new(),
            batch_meta_epochs: None,
        };
        world.register_builtin_components();
        world
    }

    /// 换环境不推进 revision：它是场景配置，不是实体状态，`state_hash` 也不含它。
    pub fn set_environment(&mut self, environment: SceneEnvironment) {
        self.environment = environment;
    }

    /// 分配新实体。持久 ID 耗尽时在修改世界前 panic。
    pub fn spawn<B: Bundle>(&mut self, bundle: B) -> EntityKey {
        let id = EntityId::from_raw(self.next_id);
        id.validate().expect("分配实体 ID 失败：游标已耗尽");
        let mut ids = B::component_ids();
        ids.sort_by_key(|id| id.0);
        let mut unique = ids.clone();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "bundle 含重复组件");
        if self.attachments.is_some() {
            assert!(
                !ids.iter()
                    .any(|id| matches!(self.factories.get(id), Some(ComponentFactory::F32(_)))),
                "项目 f32 组件须走组件数据入口"
            );
        }

        let archetype = self.archetype_for(&ids);
        let key = self.alloc_key();
        self.next_id = id.raw() + 1;
        self.by_id.insert(id, key);

        let arch = &mut self.archetypes[archetype as usize];
        bundle.insert_into(&mut arch.columns);
        arch.entities.push(key);
        let row = (arch.entities.len() - 1) as u32;

        let meta = &mut self.metas[key.index() as usize];
        meta.id = id;
        meta.alive = true;
        meta.archetype = archetype;
        meta.row = row;
        self.revision += 1;
        meta.revision = self.revision;
        self.hierarchy_epoch = self.hierarchy_epoch.wrapping_add(1);
        if ids.contains(&Script::ID) {
            self.script_epoch = self.script_epoch.wrapping_add(1);
        }
        self.invalidate_transform_cache();
        key
    }

    pub(crate) fn despawn_raw(&mut self, key: EntityKey) -> Option<EntityId> {
        self.remove_entity(key, |arch, _, row| {
            for column in arch.columns.values_mut() {
                column.swap_remove(row);
            }
        })
    }

    fn remove_entity(
        &mut self,
        key: EntityKey,
        columns: impl FnOnce(&mut Archetype, usize, usize),
    ) -> Option<EntityId> {
        let index = key.index() as usize;
        let meta = *self.metas.get(index)?;
        if !meta.alive || meta.generation != key.generation() {
            return None;
        }

        let row = meta.row as usize;
        let layout = meta.archetype as usize;
        let arch = &mut self.archetypes[layout];
        if arch.columns.contains_key(&Script::ID) {
            self.script_epoch = self.script_epoch.wrapping_add(1);
        }
        columns(arch, layout, row);
        arch.entities.swap_remove(row);
        if let Some(moved_key) = arch.entities.get(row) {
            self.metas[moved_key.index() as usize].row = row as u32;
        }
        self.metas[index].alive = false;
        self.by_id.remove(&meta.id);
        self.free.push(index as u32);
        self.bump_hierarchy_epoch();
        self.invalidate_transform_cache();
        Some(meta.id)
    }

    pub fn get<T: Component>(&self, key: EntityKey) -> Option<&T> {
        let meta = self.meta(key)?;
        let arch = self.archetypes.get(meta.archetype as usize)?;
        let column = arch.columns.get(&T::ID)?;
        let values = column.as_any().downcast_ref::<Vec<T>>()?;
        values.get(meta.row as usize)
    }

    pub fn get_mut<T: Component>(&mut self, key: EntityKey) -> Option<&mut T> {
        if T::ID == Parent::ID {
            self.bump_hierarchy_epoch();
        }
        if T::ID == Transform::ID {
            self.mark_transform_dirty(key);
            self.invalidate_transform_cache();
        }
        if T::ID == PhysicsBody::ID {
            self.physics_body_epoch = self.physics_body_epoch.wrapping_add(1);
        }
        if T::ID == Script::ID {
            self.script_epoch = self.script_epoch.wrapping_add(1);
        }
        let meta = self.meta(key)?;
        let arch = self.archetypes.get_mut(meta.archetype as usize)?;
        arch.columns
            .component_slice_mut::<T>()?
            .get_mut(meta.row as usize)
    }

    pub fn has<T: Component>(&self, key: EntityKey) -> bool {
        self.get::<T>(key).is_some()
    }

    /// 单组件不可变遍历。只访问包含 `T` 的 archetype。
    ///
    /// `Transform` 走字段分列快照（见 `transform_cache`）；其它组件由 trait 默认实现
    /// 直接读 `Vec<T>` 列。两条路径的 archetype / 行顺序和值语义一致。
    pub fn for_each<T: Component>(&self, mut f: impl FnMut(EntityKey, &T)) {
        let cache = if T::ID == Transform::ID {
            Some(self.transform_cache_snapshot())
        } else {
            None
        };
        let cache_any: &dyn Any = match &cache {
            Some(cache) => cache.as_ref(),
            None => &(),
        };
        for (archetype, arch) in self.archetypes.iter().enumerate() {
            let Some(column) = arch.columns.get(&T::ID) else {
                continue;
            };
            T::for_each_column(
                archetype,
                &arch.entities,
                column.as_ref(),
                cache_any,
                &mut f,
            );
        }
    }

    /// 单组件可变遍历。借用被拆成 `entities` / `columns` 两个字段，不越界。
    pub fn for_each_mut<T: Component>(&mut self, mut f: impl FnMut(EntityKey, &mut T)) {
        if T::ID == Parent::ID {
            self.bump_hierarchy_epoch();
        }
        if T::ID == Transform::ID {
            self.transform_dirty_all = true;
            self.invalidate_transform_cache();
        }
        if T::ID == PhysicsBody::ID {
            self.physics_body_epoch = self.physics_body_epoch.wrapping_add(1);
        }
        if T::ID == Script::ID {
            self.script_epoch = self.script_epoch.wrapping_add(1);
        }
        for arch in self.archetypes.iter_mut() {
            let Archetype {
                entities, columns, ..
            } = arch;
            let Some(values) = columns.component_slice_mut::<T>() else {
                continue;
            };
            for (key, value) in entities.iter().copied().zip(values.iter_mut()) {
                f(key, value);
            }
        }
    }

    pub fn count<T: Component>(&self) -> usize {
        self.count_component(T::ID)
    }

    /// 按反射 ID 统计已挂载的组件，包含由工程注册的动态列。
    pub fn count_component(&self, component: ComponentId) -> usize {
        self.archetypes
            .iter()
            .filter_map(|arch| arch.columns.get(&component))
            .map(|column| column.len())
            .sum()
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// 预留一段连续实体 ID，返回起始值。空间不足时在移动游标前 panic。
    pub fn reserve_entity_ids(&mut self, count: u64) -> u64 {
        let start = self.next_id;
        // 结果是区间的排他上界。上界可为 u64::MAX，区间内的 ID 仍然合法。
        self.next_id = start
            .checked_add(count)
            .expect("预留实体 ID 失败：剩余 ID 不足");
        start
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    pub fn is_alive(&self, key: EntityKey) -> bool {
        self.meta(key).is_some()
    }

    pub fn entity(&self, key: EntityKey) -> Option<EntityId> {
        self.meta(key).map(|meta| meta.id)
    }

    pub fn key(&self, id: EntityId) -> Option<EntityKey> {
        self.by_id.get(&id).copied()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// 刚体字段写入与建体所需列借出、归还的代际。它是运行时缓存判据，不进世界数据 / 哈希。
    pub fn physics_body_epoch(&self) -> u64 {
        self.physics_body_epoch
    }

    /// 当前由物理后端标记为睡眠的刚体句柄，供物理回写和诊断使用。
    pub fn physics_sleeping(&self) -> &[EntityKey] {
        &self.physics_sleeping
    }

    pub fn is_physics_sleeping(&self, key: EntityKey) -> bool {
        self.physics_sleeping.binary_search(&key).is_ok()
    }

    /// 更新睡眠刚体提示。调用方须传入当前有效句柄，列表会复用已有容量并保持有序。
    pub fn set_physics_sleeping(&mut self, sleeping: impl IntoIterator<Item = EntityKey>) {
        self.physics_sleeping.clear();
        self.physics_sleeping.extend(sleeping);
        self.physics_sleeping.sort_unstable();
        self.physics_sleeping.dedup();
    }

    /// 清除物理睡眠提示（切场景 / 恢复快照时使用）。
    pub fn clear_physics_sleeping(&mut self) {
        self.physics_sleeping.clear();
    }

    /// 层级输入的拓扑代际：只增不减，供派生系统判断能否复用节点表。
    pub fn hierarchy_epoch(&self) -> u64 {
        self.hierarchy_epoch
    }

    /// Script 组件集合或字段的变更代际，供脚本宿主判断挂载集合是否仍可复用。
    pub fn script_epoch(&self) -> u64 {
        self.script_epoch
    }

    pub(crate) fn bump_hierarchy_epoch(&mut self) {
        self.hierarchy_epoch = self.hierarchy_epoch.wrapping_add(1);
    }

    fn mark_transform_dirty(&mut self, key: EntityKey) {
        let Some(meta) = self.meta(key) else { return };
        if meta.transform_dirty {
            return;
        }
        let index = key.index() as usize;
        self.metas[index].transform_dirty = true;
        self.transform_dirty_keys.push(key);
    }

    /// 反射字段写入在知道实体 ID 时登记脏 key。
    pub(crate) fn mark_transform_dirty_by_id(&mut self, id: EntityId) {
        if let Some(key) = self.key_of(id) {
            self.mark_transform_dirty(key);
        }
    }

    /// 批字段写入已经统一完成一次缓存失效，逐实体只登记脏 key，避免重复清空队列。
    pub(crate) fn mark_transform_dirty_by_id_no_invalidate(&mut self, id: EntityId) {
        if let Some(key) = self.key_of(id) {
            if let Some(meta) = self.meta(key) {
                if !meta.transform_dirty {
                    self.metas[key.index() as usize].transform_dirty = true;
                    self.transform_dirty_keys.push(key);
                }
            }
        }
    }

    /// 取出本帧局部 Transform 脏登记：返回是否需要全量重读，`out` 为逐实体脏 key。
    #[doc(hidden)]
    pub fn take_hierarchy_transform_dirty(&mut self, out: &mut Vec<EntityKey>) -> bool {
        out.clear();
        out.append(&mut self.transform_dirty_keys);
        for &key in out.iter() {
            if let Some(meta) = self.metas.get_mut(key.index() as usize) {
                if meta.alive && meta.generation == key.generation() {
                    meta.transform_dirty = false;
                }
            }
        }
        std::mem::take(&mut self.transform_dirty_all)
    }

    pub fn archetype_count(&self) -> usize {
        self.archetypes.len()
    }

    pub fn entity_revision(&self, id: EntityId) -> Option<u64> {
        self.meta_by_id(id).map(|(_, meta)| meta.revision)
    }

    pub(crate) fn meta_by_id(&self, id: EntityId) -> Option<(usize, EntityMeta)> {
        let key = *self.by_id.get(&id)?;
        let index = key.index() as usize;
        let meta = *self.metas.get(index)?;
        if meta.alive && meta.generation == key.generation() {
            Some((index, meta))
        } else {
            None
        }
    }

    pub(crate) fn bump_revision(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    pub(crate) fn touch(&mut self, id: EntityId, revision: u64) {
        if let Some((index, _)) = self.meta_by_id(id) {
            self.metas[index].revision = revision;
        }
    }

    fn meta(&self, key: EntityKey) -> Option<EntityMeta> {
        let meta = self.metas.get(key.index() as usize).copied()?;
        if meta.alive && meta.generation == key.generation() {
            Some(meta)
        } else {
            None
        }
    }

    fn alloc_key(&mut self) -> EntityKey {
        if let Some(index) = self.free.pop() {
            let meta = &mut self.metas[index as usize];
            meta.generation = meta.generation.wrapping_add(1);
            meta.alive = true;
            meta.transform_dirty = false;
            EntityKey::new(index, meta.generation)
        } else {
            let index = self.metas.len() as u32;
            self.metas.push(EntityMeta {
                id: EntityId::from_raw(0),
                generation: 0,
                alive: true,
                transform_dirty: false,
                archetype: 0,
                row: 0,
                revision: 0,
            });
            EntityKey::new(index, 0)
        }
    }

    fn archetype_for(&mut self, ids: &[ComponentId]) -> u32 {
        if let Some(&index) = self.archetype_index.get(ids) {
            return index;
        }
        let index = self.archetypes.len() as u32;
        self.archetypes.push(Archetype::new());
        self.archetype_index.insert(ids.to_vec(), index);
        index
    }
}
