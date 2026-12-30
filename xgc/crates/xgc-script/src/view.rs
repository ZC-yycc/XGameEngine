//! 每帧只读快照：脚本在 `update(ctx)` 里看到的实体状态。
//!
//! 写操作一律进命令队列，不直接改 `World`；视图在每帧脚本调用前刷新一次
//! （`runtime::refresh_view`）。姿态、动画和相机字段保留本帧待结算的最新值，
//! 供 Lua setter 和动态路径写入按调用顺序累积。

use std::collections::{BTreeMap, BTreeSet};

use xgc_base::{EntityId, EntityKey};
use xgc_world::{
    AnimationLayers, AnimationState, Animator, BodyKind, Camera, CharacterController,
    CollisionLayer, Component, ComponentId, FieldPath, GlobalTransform, Material, MeshRenderer,
    Morph, Name, Parent, ParticleEmitter, PhysicsBody, PhysicsInput, RaycastHandle, SaveValue,
    SaveVars, Transform, UiElement, UiInteraction, Value, Velocity, World,
};

use crate::audio_api::{AudioCheckpoint, ScriptAudio};
use crate::engine_api::View;
use crate::input_api::InputView;
use crate::prefab_source::PrefabSource;
use crate::save_source::SaveSource;
use crate::scene_api::SceneContext;

mod cameras;
mod pose;

use cameras::CameraView;

/// `ui.element`（comp `0x0601`）的只读快照：布局 setter 需要「当前尺寸 / 位置」
/// 做增量修改，getter 需要文本 / 可见 / 可交互。
#[derive(Clone, Debug, Default)]
pub struct UiElementView {
    /// `panel`、`text`、`image`、`button` 中只有 `button` 能设置焦点。
    pub kind: String,
    pub anchor_min: [f32; 2],
    pub anchor_max: [f32; 2],
    pub offset_min: [f32; 2],
    pub offset_max: [f32; 2],
    pub text: String,
    pub visible: bool,
    pub interactable: bool,
}

#[derive(Clone, Debug, Default)]
pub struct EntityView {
    pub id: u64,
    pub name: String,
    pub model: String,
    pub has_mesh: bool,
    /// 是否挂着 `render.material`；缺失时读取 API 走默认值且设置静默 no-op。
    pub has_material: bool,
    pub material_base_color: [f32; 4],
    pub material_metallic: f32,
    pub material_metallic_override: bool,
    pub material_roughness: f32,
    pub material_roughness_override: bool,
    pub material_asset: String,
    /// 是否挂着 `render.morph`；脚本 `morph` 在缺组件时按 0 返回，
    /// `set_morph` 会按需补组件。
    pub has_morph: bool,
    pub morph_weights: Vec<f32>,
    pub position: Option<[f32; 3]>,
    pub rotation: [f32; 4],
    pub scale: Option<[f32; 3]>,
    pub parent: Option<EntityId>,
    pub velocity: [f32; 3],
    /// 是否有 `core.velocity`；角色脚本第一次移动时可能要先补这个组件。
    pub has_velocity: bool,
    pub body_kind: Option<BodyKind>,
    /// 是否挂着 `physics.body`；没有刚体时力 / 冲量 / 力矩 API 静默 no-op。
    pub has_physics: bool,
    /// 是否显式挂着 `core.layer`；没挂时 `layer()` 返回项目默认层 0。
    pub has_layer: bool,
    pub layer: u8,
    /// 是否有 `physics.character` 且未被 `physics.body` 接管（KCC 托管）。
    pub has_character: bool,
    /// 角色控制器是否贴地（没有 `physics.character` 的实体恒为 false）。
    pub grounded: bool,
    /// 最近一次 KCC 移动结束后的地面法线；非角色实体按 +Y。
    pub ground_normal: [f32; 3],
    /// 最近一次 KCC 移动是否处于下滑状态。
    pub sliding_down_slope: bool,
    pub anim_parameters: Option<Value>,
    /// 是否挂载 `animation.animator`。未挂载时静默跳过基础动画写入。
    pub has_animator: bool,
    /// 是否配置叠加层。空剪辑名表示未配置。
    pub has_additive: bool,
    /// 是否挂载 `particle.emitter`。未挂载时静默跳过粒子设置。
    pub has_particle: bool,
    /// 发射开关的帧内快照；setter 同帧读回新值。
    pub particle_emitting: bool,
    /// `animation.layers` 的结构化帧内视图。
    pub anim_layers: Option<Value>,
    /// `ui.element` 快照（非 UI 实体为 `None`）。
    pub ui: Option<UiElementView>,
    pub clicked: bool,
    pub hovered: bool,
    pub pressed: bool,
    /// 只有带 `ui.interaction` 的实体才有意义；焦点 setter / getter 读它。
    pub focused: bool,
    /// 实体是否带 `ui.interaction`（焦点命令只能写给有该组件的实体）。
    pub has_interaction: bool,
}

impl EntityView {
    pub(crate) fn refresh(&mut self, world: &World, id: EntityId, key: EntityKey) {
        self.id = id.raw();
        let transform = world.get::<Transform>(key);
        self.position = transform.map(|transform| transform.position);
        self.rotation = transform.map_or_else(|| Transform::default().rotation, |t| t.rotation);
        self.scale = transform.map(|transform| transform.scale);
        self.parent = world.get::<Parent>(key).map(|parent| parent.entity);

        let velocity = world.get::<Velocity>(key);
        self.has_velocity = velocity.is_some();
        self.velocity = velocity.map_or([0.0; 3], |velocity| velocity.linear);
        self.body_kind = world.get::<PhysicsBody>(key).map(PhysicsBody::kind);
        self.has_physics = self.body_kind.is_some();
        let layer = world.get::<CollisionLayer>(key);
        self.has_layer = layer.is_some();
        self.layer = layer.map_or(0, |layer| layer.index.raw());
        let character = world.get::<CharacterController>(key);
        self.has_character = character.is_some() && self.body_kind.is_none();
        self.grounded = self.has_character && character.is_some_and(|character| character.grounded);
        self.ground_normal = if self.has_character {
            character.map_or([0.0, 1.0, 0.0], |character| character.ground_normal)
        } else {
            [0.0, 1.0, 0.0]
        };
        self.sliding_down_slope =
            self.has_character && character.is_some_and(|character| character.sliding_down_slope);
        if let Some(name) = world.get::<Name>(key) {
            self.name.clone_from(&name.value);
        } else {
            self.name.clear();
        }
        if let Some(mesh) = world.get::<MeshRenderer>(key) {
            self.model.clone_from(&mesh.model);
            self.has_mesh = true;
        } else {
            self.model.clear();
            self.has_mesh = false;
        }
        if let Some(material) = world.get::<Material>(key) {
            self.has_material = true;
            self.material_base_color = material.base_color;
            self.material_metallic = material.metallic;
            self.material_metallic_override = material.metallic_override;
            self.material_roughness = material.roughness;
            self.material_roughness_override = material.roughness_override;
            self.material_asset.clone_from(&material.asset);
        } else {
            self.has_material = false;
            self.material_base_color = [1.0; 4];
            self.material_metallic = 0.0;
            self.material_metallic_override = false;
            self.material_roughness = 0.5;
            self.material_roughness_override = false;
            self.material_asset.clear();
        }

        let morph = world.get::<Morph>(key);
        self.has_morph = morph.is_some();
        self.morph_weights = morph.map_or_else(Vec::new, |morph| morph.weights.clone());

        // 动态字段路径和按名 setter 共享待结算的 Value，只投影它们实际会改的字段。
        self.anim_layers = world
            .get::<AnimationLayers>(key)
            .and_then(|layers| layers.get_field("layers"));
        self.anim_parameters = world
            .get::<AnimationState>(key)
            .and_then(|state| state.get_field("parameters"));
        let animator = world.get::<Animator>(key);
        self.has_animator = animator.is_some();
        self.has_additive = animator.is_some_and(|animator| !animator.additive_clip.is_empty());
        let particle = world.get::<ParticleEmitter>(key);
        self.has_particle = particle.is_some();
        self.particle_emitting = particle.is_some_and(|emitter| emitter.emitting);

        if let Some(element) = world.get::<UiElement>(key) {
            let ui = self.ui.get_or_insert_with(UiElementView::default);
            ui.kind.clone_from(&element.kind);
            ui.text.clone_from(&element.text);
            ui.anchor_min = element.anchor_min;
            ui.anchor_max = element.anchor_max;
            ui.offset_min = element.offset_min;
            ui.offset_max = element.offset_max;
            ui.visible = element.visible;
            ui.interactable = element.interactable;
        } else {
            self.ui = None;
        }
        let interaction = world.get::<UiInteraction>(key);
        self.has_interaction = interaction.is_some();
        let interaction = interaction.copied().unwrap_or_default();
        self.clicked = interaction.clicked;
        self.hovered = interaction.hovered;
        self.pressed = interaction.pressed;
        self.focused = interaction.focused;
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ActionState {
    pub down: bool,
    pub pressed: bool,
    pub released: bool,
}

#[derive(Clone, Debug)]
struct MountCheckpoint {
    spawn_cursor: u64,
    audio: AudioCheckpoint,
    body_velocity_count: usize,
    physics_input_count: usize,
    character_move_count: usize,
    particle_bursts: usize,
    entities: Vec<EntityView>,
    method_writes: Vec<(EntityId, ComponentId, String, Value)>,
    removed_components: BTreeSet<(u64, ComponentId)>,
    pending_destroy: BTreeSet<u64>,
    cameras: Vec<(usize, Camera)>,
    // 外层 None 表示初始化未请求切换，内层 None 表示初始化前没有请求。
    scene_request: Option<Option<String>>,
    // 只有初始化真的改过重力才记录旧值，失败时整体还原。
    gravity: Option<(Option<[f32; 3]>, bool)>,
    game_paused: bool,
    cutscene_request: Option<crate::CutsceneRequest>,
    // 时间倍率同样只在初始化真的设置过时记录旧值，失败时整体还原。
    time_scale: Option<(Option<f32>, bool)>,
    // 存档请求与变量表同样只在初始化改过时记录旧值；存档来源不随初始化回滚。
    save_request: Option<Option<String>>,
    load_request: Option<Option<String>>,
    save_vars: Option<SaveVars>,
}

#[derive(Clone, Debug, Default)]
pub struct ScriptView {
    pub(crate) methods: xgc_world::MethodView,
    pub(crate) removed_components: BTreeSet<(u64, ComponentId)>,
    pub delta: f32,
    pub time: f32,
    /// 脚本时间倍率；`None` 表示尚未写入，读取按默认 1.0。
    ///
    /// 用 `Option` 而不是 `f32` 是为了让派生 `Default` 的公开视图也默认 1.0，
    /// 否则独立 `LuaHost` 在未刷新视图时会读到 0 倍率。
    time_scale: Option<f32>,
    time_scale_dirty: bool,
    pub(crate) game_paused: bool,
    // 以步首的派发路径为准。暂停回调请求恢复后，本次仍不能重读过场通知。
    pub(crate) in_paused_update: bool,
    pub(crate) cutscene_request: Option<crate::CutsceneRequest>,
    pub(crate) cutscene: Option<Box<crate::CutsceneStatus>>,
    pub entities: Vec<EntityView>,
    // 只对运行时自己刷新的视图使用二分。公开 LuaHost 的调用方仍可提供任意行序。
    entities_sorted: bool,
    pub actions: BTreeMap<String, ActionState>,
    /// 模拟量轴：`axis(ctx, "MoveX")` 读这里。与动作一样由宿主每帧写入。
    pub axes: BTreeMap<String, f32>,
    /// 宿主每步写入的键鼠快照；刷新实体时保留，由 `set_raw_input` 整份替换。
    pub(crate) input: InputView,
    /// 同一播放会话内所有脚本共用音量与命令队列。
    pub audio: ScriptAudio,
    pub(crate) scene: Option<SceneContext>,
    pub(crate) language: xgc_base::Language,
    pub(crate) scene_request: Option<String>,
    /// 刚体指令跟随本帧脚本批次提交，初始化预检会撤销候选写入。
    pub(crate) body_velocities: Vec<(EntityId, [f32; 3])>,
    /// 本帧脚本登记的力 / 冲量 / 力矩，帧末按顺序交给下一物理固定步。
    pub(crate) physics_inputs: Vec<(EntityId, PhysicsInput)>,
    /// 本帧脚本登记的一次性角色位移（米），帧末交给世界队列。
    pub(crate) character_moves: Vec<(EntityId, [f32; 3])>,
    /// 当前物理后端的只读查询入口；独立 `LuaHost` 未接物理时为空句柄，查询返回未命中。
    pub(crate) raycast: RaycastHandle,
    /// 脚本视角的重力；`None` 表示尚未从世界刷新，读取时按默认重力处理。
    gravity: Option<[f32; 3]>,
    gravity_dirty: bool,
    /// 本帧脚本登记的爆发请求；宿主在粒子推进前取走，下一帧刷新会丢弃残留。
    pub(crate) particle_bursts: Vec<(EntityId, u32)>,
    /// 下一帧可用的实体 ID（每帧从世界的 ID 分配游标重置）。
    ///
    /// 共用世界计数器派生的游标，避免同帧多次生成时与待结算实体撞号。
    pub spawn_cursor: u64,
    /// 宿主注入的预制体来源。独立 `LuaHost` 未注入时无法加载预制体。
    pub(crate) prefab_source: Option<std::rc::Rc<PrefabSource>>,
    /// 宿主注入的存档来源。缺少来源时禁止文件查询与变量读写。
    pub(crate) save_source: Option<std::rc::Rc<SaveSource>>,
    /// 跨脚本共享的存档变量表（全局跨场景保留；每实体变量跟实体走）。
    pub(crate) save_vars: SaveVars,
    /// 本帧脚本登记的一次存档 / 读档请求（各自最后一条生效，宿主帧末取走）。
    pub(crate) save_request: Option<String>,
    pub(crate) load_request: Option<String>,
    /// 本帧 `ui_spawn_*` 生成、命令还没结算的实体。
    ///
    /// 命令到帧末才结算。这里补一份快照，供同帧的 `ui_has`、样式设置和
    /// `ui_set_focus` 按新 ID 查找。下一帧的 `refresh_view` 从世界重建视图并清空记录。
    pub pending_spawns: BTreeMap<u64, EntityView>,
    /// 本帧已被 `destroy` 标记、命令尚未结算的实体；同帧查找必须看不见。
    pending_destroy: BTreeSet<u64>,
    parent_transforms: Vec<GlobalTransform>,
    cameras: Vec<CameraView>,
    mount_checkpoint: Option<MountCheckpoint>,
}

impl ScriptView {
    /// 顶层初始化可能写帧内视图，只记录它碰过的行，避免每次初装都复制整张表。
    pub(crate) fn initialize<T>(
        view: &View,
        keep_effects: impl FnOnce(&T) -> bool,
        load: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        {
            let mut view = view.borrow_mut();
            debug_assert!(view.mount_checkpoint.is_none());
            view.mount_checkpoint = Some(MountCheckpoint {
                spawn_cursor: view.spawn_cursor,
                audio: view.audio.checkpoint(),
                body_velocity_count: view.body_velocities.len(),
                physics_input_count: view.physics_inputs.len(),
                character_move_count: view.character_moves.len(),
                particle_bursts: view.particle_bursts.len(),
                entities: Vec::new(),
                method_writes: Vec::new(),
                removed_components: view.removed_components.clone(),
                pending_destroy: view.pending_destroy.clone(),
                cameras: Vec::new(),
                scene_request: None,
                gravity: None,
                game_paused: view.game_paused,
                cutscene_request: view.cutscene_request,
                time_scale: None,
                save_request: None,
                load_request: None,
                save_vars: None,
            });
        }
        let result = load();
        let mut view = view.borrow_mut();
        let checkpoint = view.mount_checkpoint.take().expect("初始化已建立检查点");
        if !result.as_ref().is_ok_and(keep_effects) {
            for (id, component, field, before) in checkpoint.method_writes.into_iter().rev() {
                view.methods.stage(id, component, &field, &before);
            }
            view.removed_components = checkpoint.removed_components;
            for saved in checkpoint.entities {
                if let Some(row) = view.entity_mut(saved.id) {
                    *row = saved;
                }
            }
            view.restore_cameras(checkpoint.cameras);
            view.pending_destroy = checkpoint.pending_destroy;
            view.spawn_cursor = checkpoint.spawn_cursor;
            view.pending_spawns
                .retain(|id, _| *id < checkpoint.spawn_cursor);
            view.game_paused = checkpoint.game_paused;
            view.cutscene_request = checkpoint.cutscene_request;
            view.audio.restore(checkpoint.audio);
            view.body_velocities
                .truncate(checkpoint.body_velocity_count);
            view.physics_inputs.truncate(checkpoint.physics_input_count);
            view.character_moves
                .truncate(checkpoint.character_move_count);
            view.particle_bursts.truncate(checkpoint.particle_bursts);
            if let Some(request) = checkpoint.scene_request {
                view.scene_request = request;
            }
            if let Some((gravity, dirty)) = checkpoint.gravity {
                view.gravity = gravity;
                view.gravity_dirty = dirty;
            }
            if let Some((time_scale, dirty)) = checkpoint.time_scale {
                view.time_scale = time_scale;
                view.time_scale_dirty = dirty;
            }
            if let Some(request) = checkpoint.save_request {
                view.save_request = request;
            }
            if let Some(request) = checkpoint.load_request {
                view.load_request = request;
            }
            if let Some(vars) = checkpoint.save_vars {
                view.save_vars = vars;
            }
        }
        result
    }

    /// 脚本可读的会话时间倍率，首次刷新前默认为 1.0。
    pub(crate) fn time_scale(&self) -> f32 {
        self.time_scale.unwrap_or(1.0)
    }

    /// 登记本帧倍率修改；初始化预检失败时回滚到第一次修改前的值。
    pub(crate) fn stage_time_scale(&mut self, scale: f32) {
        let previous = (self.time_scale, self.time_scale_dirty);
        if let Some(checkpoint) = &mut self.mount_checkpoint {
            checkpoint.time_scale.get_or_insert(previous);
        }
        self.time_scale = Some(scale);
        self.time_scale_dirty = true;
    }

    pub(crate) fn reset_time_scale(&mut self, scale: f32) {
        self.time_scale = Some(scale);
        self.time_scale_dirty = false;
    }

    pub(crate) fn take_time_scale(&mut self) -> Option<f32> {
        if !self.time_scale_dirty {
            return None;
        }
        self.time_scale_dirty = false;
        Some(self.time_scale())
    }

    /// 脚本读到的会话重力；尚未刷新时也返回物理求解的默认值。
    pub(crate) fn gravity(&self) -> [f32; 3] {
        self.gravity.unwrap_or(xgc_world::DEFAULT_GRAVITY)
    }

    /// 登记本帧重力修改；初始化预检失败时回滚到第一次修改前的值。
    pub(crate) fn stage_gravity(&mut self, gravity: [f32; 3]) {
        let previous = (self.gravity, self.gravity_dirty);
        if let Some(checkpoint) = &mut self.mount_checkpoint {
            checkpoint.gravity.get_or_insert(previous);
        }
        self.gravity = Some(gravity);
        self.gravity_dirty = true;
    }

    pub(crate) fn reset_physics_gravity(&mut self, gravity: [f32; 3]) {
        self.gravity = Some(gravity);
        self.gravity_dirty = false;
    }

    pub(crate) fn take_physics_gravity(&mut self) -> Option<[f32; 3]> {
        if !self.gravity_dirty {
            return None;
        }
        self.gravity_dirty = false;
        Some(self.gravity())
    }

    pub(crate) fn request_scene(&mut self, path: String) {
        let previous = self.scene_request.replace(path);
        if let Some(checkpoint) = &mut self.mount_checkpoint {
            // 只在初始化真的写请求时移动旧值，同一次初始化的后续写入不能覆盖它。
            checkpoint.scene_request.get_or_insert(previous);
        }
    }

    /// 记录一次可能改动存档变量的顶层初始化写入；失败回滚到第一次改动前。
    fn checkpoint_save_vars(&mut self) {
        if let Some(checkpoint) = &mut self.mount_checkpoint {
            if checkpoint.save_vars.is_none() {
                checkpoint.save_vars = Some(self.save_vars.clone());
            }
        }
    }

    pub(crate) fn has_save(&self, slot: &str) -> bool {
        self.save_source
            .as_ref()
            .is_some_and(|source| source.has_save(slot))
    }

    pub(crate) fn save_slots(&self) -> Vec<String> {
        self.save_source
            .as_ref()
            .map_or_else(Vec::new, |source| source.save_slots())
    }

    pub(crate) fn save_var(&self, key: &str) -> Option<&SaveValue> {
        self.save_source
            .as_ref()
            .and_then(|_| self.save_vars.global(key))
    }

    pub(crate) fn set_save_var(&mut self, key: &str, value: SaveValue) -> bool {
        if self.save_source.is_none() || !value.is_finite() {
            return false;
        }
        self.checkpoint_save_vars();
        self.save_vars.set_global(key, value)
    }

    pub(crate) fn remove_save_var(&mut self, key: &str) -> bool {
        if self.save_source.is_none() {
            return false;
        }
        self.checkpoint_save_vars();
        self.save_vars.remove_global(key)
    }

    pub(crate) fn entity_save_var(&self, id: EntityId, key: &str) -> Option<&SaveValue> {
        self.save_source
            .as_ref()
            .and_then(|_| self.save_vars.entity(id, key))
    }

    pub(crate) fn set_entity_save_var(
        &mut self,
        id: EntityId,
        key: &str,
        value: SaveValue,
    ) -> bool {
        if self.save_source.is_none() || !value.is_finite() {
            return false;
        }
        self.checkpoint_save_vars();
        self.save_vars.set_entity(id, key, value)
    }

    pub(crate) fn clear_entity_save_vars(&mut self, id: EntityId) {
        self.checkpoint_save_vars();
        self.save_vars.clear_entity(id);
    }

    pub(crate) fn request_save(&mut self, slot: String) {
        let previous = self.save_request.replace(slot);
        if let Some(checkpoint) = &mut self.mount_checkpoint {
            checkpoint.save_request.get_or_insert(previous);
        }
    }

    pub(crate) fn request_load(&mut self, slot: String) {
        let previous = self.load_request.replace(slot);
        if let Some(checkpoint) = &mut self.mount_checkpoint {
            checkpoint.load_request.get_or_insert(previous);
        }
    }

    pub(crate) fn take_save_request(&mut self) -> Option<String> {
        self.save_request.take()
    }

    pub(crate) fn take_load_request(&mut self) -> Option<String> {
        self.load_request.take()
    }

    pub(crate) fn clear_save_requests(&mut self) {
        self.save_request = None;
        self.load_request = None;
    }

    pub(crate) fn save_vars(&self) -> &SaveVars {
        &self.save_vars
    }

    pub(crate) fn save_vars_mut(&mut self) -> &mut SaveVars {
        &mut self.save_vars
    }

    pub(crate) fn action_mut(&mut self, name: &str) -> &mut ActionState {
        if !self.actions.contains_key(name) {
            self.actions.insert(name.to_owned(), ActionState::default());
        }
        self.actions.get_mut(name).expect("动作状态已插入")
    }

    pub(crate) fn refresh_entities(&mut self, world: &World, keys: &mut [(EntityId, EntityKey)]) {
        // 同名查找也依赖持久 ID 顺序，运行时槽位复用不能改变首占实体。
        keys.sort_unstable_by_key(|&(id, _)| id);
        self.methods.refresh(world);
        self.removed_components.clear();
        self.entities.resize_with(keys.len(), EntityView::default);
        for (row, &(id, key)) in self.entities.iter_mut().zip(keys.iter()) {
            row.refresh(world, id, key);
        }
        self.entities_sorted = true;
        self.pending_destroy.clear();
    }

    fn entity_index(&self, id: u64) -> Option<usize> {
        if self.entities_sorted {
            self.entities.binary_search_by_key(&id, |row| row.id).ok()
        } else {
            self.entities.iter().position(|row| row.id == id)
        }
    }

    pub fn entity(&self, id: u64) -> Option<&EntityView> {
        if self.pending_destroy.contains(&id) {
            return None;
        }
        match self.entity_index(id) {
            Some(index) => Some(&self.entities[index]),
            None => self.pending_spawns.get(&id),
        }
    }

    pub(crate) fn entity_mut(&mut self, id: u64) -> Option<&mut EntityView> {
        if self.pending_destroy.contains(&id) {
            return None;
        }
        let row = match self.entity_index(id) {
            Some(index) => &mut self.entities[index],
            None => self.pending_spawns.get_mut(&id)?,
        };
        if let Some(checkpoint) = &mut self.mount_checkpoint {
            if !checkpoint.entities.iter().any(|saved| saved.id == id) {
                checkpoint.entities.push(row.clone());
            }
        }
        Some(row)
    }

    pub(crate) fn stage_field(
        &mut self,
        id: u64,
        component: ComponentId,
        field: &str,
        value: &Value,
    ) {
        // 视图跟随调用顺序，实际校验与提交由世界事务负责。
        let entity = EntityId::from_raw(id);
        let before = self.methods.stage(entity, component, field, value);
        if let (Some(checkpoint), Some(before)) = (&mut self.mount_checkpoint, before) {
            checkpoint
                .method_writes
                .push((entity, component, field.to_owned(), before));
        }
        if component == Velocity::ID && field == "linear" {
            if let Some(row) = self.entity_mut(id).filter(|row| row.has_velocity) {
                row.velocity = value.as_vec3().unwrap_or(row.velocity);
            }
            return;
        }
        if component == Transform::ID {
            if let Some(row) = self.entity_mut(id).filter(|row| row.position.is_some()) {
                match field {
                    "position" => row.position = value.as_vec3().or(row.position),
                    "rotation" => row.rotation = value.as_quat().unwrap_or(row.rotation),
                    "scale" => row.scale = value.as_vec3().or(row.scale),
                    _ => {}
                }
            }
            return;
        }
        if component == Camera::ID {
            self.stage_camera_field(EntityId::from_raw(id), field, value);
            return;
        }
        if component == ParticleEmitter::ID {
            if field == "emitting" {
                if let Some(row) = self.entity_mut(id) {
                    row.particle_emitting = value.as_bool().unwrap_or(row.particle_emitting);
                }
            }
            return;
        }
        if component == CollisionLayer::ID {
            if field == "index" {
                if let Some(row) = self.entity_mut(id) {
                    if let Value::I64(index) = value {
                        row.has_layer = true;
                        row.layer = (*index as u8) & 31;
                    }
                }
            }
            return;
        }
        if component == Material::ID {
            let Some(row) = self.entity_mut(id).filter(|row| row.has_material) else {
                return;
            };
            match field {
                "base_color" => {
                    if let Some(color) = value.as_vec4() {
                        row.material_base_color = color;
                    }
                }
                "metallic" => {
                    if let Some(metallic) = value.as_f32() {
                        row.material_metallic = metallic;
                        row.material_metallic_override = true;
                    }
                }
                "metallic_override" => {
                    if let Some(flag) = value.as_bool() {
                        row.material_metallic_override = flag;
                    }
                }
                "roughness" => {
                    if let Some(roughness) = value.as_f32() {
                        row.material_roughness = roughness;
                        row.material_roughness_override = true;
                    }
                }
                "roughness_override" => {
                    if let Some(flag) = value.as_bool() {
                        row.material_roughness_override = flag;
                    }
                }
                "asset" => {
                    if let Some(asset) = value.as_string() {
                        row.material_asset = asset.to_owned();
                    }
                }
                _ => {}
            }
            return;
        }
        if component == Morph::ID {
            if field == "weights" {
                if let Some(row) = self.entity_mut(id).filter(|row| row.has_morph) {
                    if let Value::List(items) = value {
                        row.morph_weights = items
                            .iter()
                            .map(|item| item.as_f32().unwrap_or(0.0))
                            .collect();
                    }
                }
            }
            return;
        }
        if component != AnimationState::ID && component != AnimationLayers::ID {
            return;
        }
        let Ok(path) = FieldPath::parse(field) else {
            return;
        };
        let Some(row) = self.entity_mut(id) else {
            return;
        };
        let staged = match (component, path.root()) {
            (AnimationState::ID, "parameters") => row.anim_parameters.as_mut(),
            (AnimationLayers::ID, "layers") => row.anim_layers.as_mut(),
            _ => None,
        };
        if let Some(staged) = staged {
            let _ = path.replace(staged, value.clone());
        }
    }

    pub fn by_name(&self, name: &str) -> Option<&EntityView> {
        self.entities
            .iter()
            .find(|entity| !self.pending_destroy.contains(&entity.id) && entity.name == name)
            .or_else(|| {
                self.pending_spawns
                    .values()
                    .find(|entity| entity.name == name)
            })
    }

    pub(crate) fn entity_count(&self) -> usize {
        self.entities
            .iter()
            .filter(|entity| !self.pending_destroy.contains(&entity.id))
            .count()
            + self.pending_spawns.len()
    }

    pub(crate) fn entity_at(&self, index: usize) -> Option<u64> {
        let mut remaining = index;
        for entity in &self.entities {
            if self.pending_destroy.contains(&entity.id) {
                continue;
            }
            if remaining == 0 {
                return Some(entity.id);
            }
            remaining -= 1;
        }
        self.pending_spawns
            .values()
            .nth(remaining)
            .map(|entity| entity.id)
    }

    pub(crate) fn mark_destroyed(&mut self, id: u64) {
        self.pending_spawns.remove(&id);
        self.pending_destroy.insert(id);
        // 实体变量跟实体走：销毁后残留的键会串到复用同一 ID 的新实体上。
        self.clear_entity_save_vars(EntityId::from_raw(id));
    }

    pub(crate) fn is_destroyed(&self, id: u64) -> bool {
        self.pending_destroy.contains(&id)
    }
}
