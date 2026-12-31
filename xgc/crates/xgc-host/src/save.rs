//! 存档的帧末执行器：捕获 / 套用世界状态并与脚本共享变量表对接。
//!
//! 帧末先保存，再读档并在目标场景套用状态。最后处理显式切场景请求，
//! 这样同帧的显式请求仍能覆盖读档选择的场景。
//! 槽名、文件布局与校验统一走 `xgc-store`，这里只负责把世界 / 脚本 / 物理状态接起来。

use std::collections::{BTreeSet, HashMap};

use xgc_base::{EntityId, EntityKey};
use xgc_world::{
    CharacterController, EntityState, PhysicsBody, SaveApplyReport, SaveGame, Transform, Velocity,
};

use crate::ScriptedRunner;
use std::sync::Arc;
use std::time::Instant;
mod writer;
pub(crate) use writer::{Failure, Writer};

/// 从快照开始到文件替换完成的实测。重试沿用快照，快照耗时为零。
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct SaveTimes {
    pub snapshot_ns: u64,
    pub queue_ns: u64,
    pub root_ns: u64,
    pub write: xgc_store::SaveWriteTimes,
    pub total_ns: u64,
}

/// 保存与切场可以在同一步发生。重试时必须写入切场前的快照。
pub(super) struct Checkpoint {
    slot: String,
    snapshot: Option<SaveGame>,
}

impl ScriptedRunner {
    /// 宿主决定用途与游戏身份。未绑定时拒绝存取，禁止退回资产目录。
    pub fn set_user_data(&mut self, data: xgc_store::UserData) {
        // 不允许将未完成的写入转交给另一用户、游戏或用途。
        self.wait_for_save();
        self.last_save = None;
        let exists = data.clone();
        let before_exists = self.writer.before_read();
        let before_list = self.writer.before_read();
        let list = data.clone();
        self.runtime.set_save_source(xgc_script::SaveSource::new(
            move |slot| {
                before_exists();
                exists
                    .root()
                    .is_ok_and(|p| xgc_store::save_exists(&p, slot))
            },
            move || {
                before_list();
                list.root()
                    .map(|p| xgc_store::list_saves(&p))
                    .unwrap_or_default()
            },
        ));
        self.load_preferences(&data);
        self.user_data = Some(data);
    }

    fn user_data_root(&self) -> Result<std::path::PathBuf, String> {
        self.user_data
            .as_ref()
            .ok_or("宿主未绑定用户数据目录")?
            .root()
    }

    /// 每帧至多一条保存、一条读取错误。失败的读档不会终止当前会话。
    pub fn drain_save_errors(&mut self) -> impl Iterator<Item = String> + '_ {
        self.save_errors.drain(..)
    }

    /// 提交的快照是否仍待宿主确认。写线程完成后须轮询或等待才会发布结果。
    pub fn save_pending(&self) -> bool {
        self.writer.len() > 0
    }

    /// 两份快照均未结算时，实窗保留输入和追帧额度，继续处理系统事件。
    pub fn save_queue_full(&self) -> bool {
        self.writer.full()
    }

    /// 按请求顺序收取一份回执。非阻塞时若无结果，保留原状态。
    pub fn settle_next_save(&mut self, wait: bool) -> bool {
        let Some(result) = self.writer.receive(wait) else {
            return false;
        };
        self.last_save = Some(result.map_err(|(err, pending)| {
            self.save_failure(format!("存档失败 '{}': {err}", pending[0].slot));
            pending
        }));
        true
    }

    /// 供读档、单步、回放和退出等必须知道落盘结果的边界调用。
    pub fn wait_for_save(&mut self) {
        while self.settle_next_save(true) {}
    }

    fn submit_save(&mut self, checkpoint: Arc<Checkpoint>, start: Instant, capture: u64) {
        if let Err(err) = self
            .writer
            .submit(self.user_data.as_ref(), &checkpoint, start, capture)
        {
            self.save_failure(format!("存档失败 '{}': {err}", checkpoint.slot));
            self.last_save = Some(Err([checkpoint].into()));
        }
    }

    /// 仍有写入未确认时，不显示前一份快照的成功提示。
    pub fn last_save_succeeded(&self) -> Option<bool> {
        if self.save_pending() {
            return None;
        }
        self.last_save.as_ref().map(Result::is_ok)
    }

    pub fn last_save_times(&self) -> Option<SaveTimes> {
        self.last_save.as_ref()?.as_ref().ok().copied()
    }

    /// 失败时保留尚未执行的快照。逐份重试，成功的快照不会二次执行。
    pub fn retry_failed_save(&mut self) -> bool {
        let Some(Err(failed)) = &self.last_save else {
            return false;
        };
        let mut remaining = failed.clone();
        while let Some(checkpoint) = remaining.pop_front() {
            if checkpoint.snapshot.is_none() {
                remaining.push_front(checkpoint);
                self.last_save = Some(Err(remaining));
                return false;
            }
            self.last_save = None;
            self.submit_save(checkpoint, Instant::now(), 0);
            self.wait_for_save();
            if let Some(Err(failed)) = &mut self.last_save {
                failed.append(&mut remaining);
                return false;
            }
        }
        true
    }

    pub fn discard_failed_save(&mut self) {
        if matches!(self.last_save, Some(Err(_))) {
            self.last_save = None;
        }
    }

    fn save_failure(&mut self, message: String) {
        eprintln!("{message}");
        self.save_errors.push(message);
    }

    /// 帧末统一结算脚本登记的存档 / 读档 / 切场景请求。
    pub(super) fn apply_frame_end_requests(&mut self) -> Result<(), String> {
        let save_slot = self.runtime.take_save_request();
        let load_slot = self.runtime.take_load_request();
        let scene_path = self.runtime.take_scene_request();
        if load_slot.is_some() && scene_path.is_some() {
            eprintln!(
                "warning: 同一帧既请求读档又请求切场景：读档会先套用，帧末的切场景随后覆盖它（只保留一个）"
            );
        }
        if save_slot.is_some() || (load_slot.is_none() && scene_path.is_none()) {
            self.follow_streaming()?;
        }
        if let Some(slot) = save_slot {
            let start = Instant::now();
            let snapshot = self.capture_save();
            let capture = start.elapsed().as_nanos() as u64;
            match snapshot {
                Ok(save) => self.submit_save(
                    Arc::new(Checkpoint {
                        slot,
                        snapshot: Some(save),
                    }),
                    start,
                    capture,
                ),
                Err(err) => {
                    self.wait_for_save();
                    self.save_failure(format!("存档失败 '{slot}': {err}"));
                    let mut failed = self
                        .last_save
                        .take()
                        .and_then(Result::err)
                        .unwrap_or_default();
                    failed.push_back(Arc::new(Checkpoint {
                        slot,
                        snapshot: None,
                    }));
                    self.last_save = Some(Err(failed));
                }
            }
        }
        if let Some(slot) = load_slot {
            self.wait_for_save();
            match self.load_game(&slot) {
                Ok(report) => eprintln!(
                    "已读档 '{slot}': 套用 {} 个实体，跳过 {} 个（存档里多出来的），切换场景={}",
                    report.applied, report.missing, report.scene_switched
                ),
                Err(err) => self.save_failure(format!("读档失败 '{slot}': {err}")),
            }
        }
        if let Some(path) = scene_path {
            if let Err(err) = self.switch_scene(&path) {
                eprintln!("scene: 切换场景 '{path}' 失败：{err}");
            }
        }
        Ok(())
    }

    fn capture_save(&self) -> Result<SaveGame, String> {
        let mut save = SaveGame::new();
        save.origin = self.world().origin();
        save.scene = self
            .runtime
            .current_scene()
            .map(|scene| scene.to_string())
            .unwrap_or_default();
        save.game_time = self.runtime.time();
        let world = self.simulation.world();
        if let Some(cells) = &self.cells {
            save.cells = cells.checkpoint(world, &self.runtime.save_vars())?;
        }
        for (id, key) in world.entity_keys() {
            if self
                .cells
                .as_ref()
                .is_none_or(|cells| cells.home(id).is_none())
            {
                save.entities.push(capture_entity(world, id, key));
            }
        }
        self.runtime.write_save_vars(&mut save);
        Ok(save)
    }

    fn load_game(&mut self, slot: &str) -> Result<SaveApplyReport, String> {
        let root = self.user_data_root()?;
        let save = xgc_store::read_save(&root, slot)
            .map_err(|err| format!("{}：{err}", root.display()))?;
        let current = self
            .runtime
            .current_scene()
            .map(|scene| scene.to_string())
            .unwrap_or_default();
        let mut scene_switched = false;
        let switching =
            !save.scene.is_empty() && !xgc_script::same_scene_path(&save.scene, &current);
        if !save.cells.catalog.is_empty() {
            if switching {
                return Err(format!("槽位 {slot} 的分区目录未在目标场景登记"));
            }
            let stream = self
                .cells
                .as_mut()
                .ok_or_else(|| format!("槽位 {slot} 需要先登记分区目录"))?;
            let shift = stream
                .restore(&mut self.simulation, &save)
                .map_err(|err| format!("槽位 {slot} 的分区恢复失败：{err}"))?;
            self.translate_stages(shift);
        } else if self.cells.is_some() && !switching {
            return Err(format!("槽位 {slot} 不包含当前场景的分区目录"));
        }
        if switching {
            self.switch_scene(&save.scene)?;
            scene_switched = true;
        }
        let mut report = self.apply_save(&save);
        report.scene_switched = scene_switched;
        Ok(report)
    }

    fn apply_save(&mut self, save: &SaveGame) -> SaveApplyReport {
        self.rebase(save.origin);
        let world = self.simulation.world_mut();
        // 世界保证 ID 唯一。索引按首次出现建表，避免条目被重复覆盖。
        let mut first_seen: HashMap<EntityId, EntityKey> = HashMap::new();
        let mut live = BTreeSet::new();
        for (id, key) in world.entity_keys() {
            live.insert(id);
            first_seen.entry(id).or_insert(key);
        }
        let mut report = SaveApplyReport::default();
        for state in &save.entities {
            let entity = EntityId::from_raw(state.id);
            let Some(&key) = first_seen.get(&entity) else {
                report.missing += 1;
                continue;
            };
            report.applied += 1;
            if let Some(transform) = world.get_mut::<Transform>(key) {
                transform.position = state.position;
                transform.rotation = normalized_rotation(state.rotation);
                transform.scale = state.scale;
            }
            if let Some(velocity) = world.get_mut::<Velocity>(key) {
                velocity.linear = state.linear_velocity;
            }
            if let Some(character) = world.get_mut::<CharacterController>(key) {
                // 角色运行期状态不属于存档：清掉上一段运动的贴地 / 滑坡 / 跳跃请求。
                character.grounded = false;
                character.ground_normal = [0.0, 1.0, 0.0];
                character.sliding_down_slope = false;
                character.jump = false;
            }
        }
        // 读档在固定步之后。立即刷新父链上的相机和模型，避免以旧世界位姿绘制第一帧。
        // 不再推进模拟，也保留下一次增量更新所需的脏标记。
        xgc_sim::HierarchySystem::refresh_scene_globals(world);
        // 第二遍：所有局部 Transform 都写完之后再按父链合成世界位姿。若在第一遍里
        // 算，父节点 ID 排在子节点后面时读到的还是父节点旧位姿。求解器刚体恢复必须
        // 用这里的存档位姿，不能等下一物理步从 ECS 重算 —— 默认调度里 VelocitySystem
        // 会先用存档速度推进 ECS Transform。
        for state in &save.entities {
            let entity = EntityId::from_raw(state.id);
            let Some(&key) = first_seen.get(&entity) else {
                continue;
            };
            if world.has::<PhysicsBody>(key) {
                if let Some(transform) = xgc_sim::body_world_transform(world, key) {
                    world.queue_body_restore(
                        entity,
                        transform,
                        state.linear_velocity,
                        state.angular_velocity,
                    );
                }
            }
        }
        live.extend(
            save.cells
                .changed
                .iter()
                .map(|c| EntityId::from_raw(c.entity.id)),
        );
        self.runtime.apply_save_vars(save);
        self.runtime.retain_save_entities(&live);
        report
    }
}

pub(super) fn capture_entity(
    world: &xgc_world::World,
    id: EntityId,
    key: EntityKey,
) -> EntityState {
    let transform = world.get::<Transform>(key).copied().unwrap_or_default();
    let (linear_velocity, angular_velocity) = if world.has::<PhysicsBody>(key) {
        match world.body_motion(id) {
            Some(motion) => (motion.linear, motion.angular),
            // 没有物理后端（独立世界 / 物理尚未步进）时退回 ECS 速度，保持可往返。
            None => (
                world
                    .get::<Velocity>(key)
                    .map_or([0.0; 3], |velocity| velocity.linear),
                [0.0; 3],
            ),
        }
    } else {
        // 运动学角色和无刚体实体的线速度均来自 ECS。
        (
            world.get::<Velocity>(key).map_or([0.; 3], |v| v.linear),
            [0.; 3],
        )
    };
    EntityState {
        id: id.raw(),
        position: transform.position,
        rotation: transform.rotation,
        scale: transform.scale,
        linear_velocity,
        angular_velocity,
        vars: Default::default(),
    }
}

/// 校验只保证接近单位长度，恢复刚体前还要把四元数归一化。
pub(super) fn normalized_rotation(rotation: [f32; 4]) -> [f32; 4] {
    let len_sq = rotation.iter().map(|value| value * value).sum::<f32>();
    let len = len_sq.sqrt();
    if len.is_finite() && len > 0.0 {
        [
            rotation[0] / len,
            rotation[1] / len,
            rotation[2] / len,
            rotation[3] / len,
        ]
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}
