//! 存档的帧末执行器：捕获 / 套用世界状态并与脚本共享变量表对接。
//!
//! 顺序照旧端 `World::update` 的帧末：先 `save_game`，再 `load_game`（读档先切场景
//! 再套状态），最后才是显式的场景切换请求（同帧显式请求覆盖读档切出的场景）。
//! 槽名、文件布局与校验统一走 `xgc-store`，这里只负责把世界 / 脚本 / 物理状态接起来。

use std::collections::{BTreeSet, HashMap};

use xgc_base::{EntityId, EntityKey};
use xgc_world::{
    CharacterController, EntityState, PhysicsBody, SaveApplyReport, SaveGame, Transform, Velocity,
};

use crate::ScriptedRunner;

impl ScriptedRunner {
    /// 帧末统一结算脚本登记的存档 / 读档 / 切场景请求。
    pub(super) fn apply_frame_end_requests(&mut self) {
        let save_slot = self.runtime.take_save_request();
        let load_slot = self.runtime.take_load_request();
        let scene_path = self.runtime.take_scene_request();
        if load_slot.is_some() && scene_path.is_some() {
            eprintln!(
                "warning: 同一帧既请求读档又请求切场景：读档会先套用，帧末的切场景随后覆盖它（只保留一个）"
            );
        }
        if let Some(slot) = save_slot {
            match self.save_game(&slot) {
                Ok(path) => eprintln!("已存档: {path}"),
                Err(err) => eprintln!("存档失败 '{slot}': {err}"),
            }
        }
        if let Some(slot) = load_slot {
            match self.load_game(&slot) {
                Ok(report) => eprintln!(
                    "已读档 '{slot}': 套用 {} 个实体，跳过 {} 个（存档里多出来的），切换场景={}",
                    report.applied, report.missing, report.scene_switched
                ),
                Err(err) => eprintln!("读档失败 '{slot}': {err}"),
            }
        }
        if let Some(path) = scene_path {
            if let Err(err) = self.switch_scene(&path) {
                eprintln!("scene: 切换场景 '{path}' 失败：{err}");
            }
        }
    }

    fn save_game(&mut self, slot: &str) -> Result<String, String> {
        let save = self.capture_save();
        xgc_store::write_save(self.assets.root(), slot, &save).map_err(|err| err.to_string())
    }

    fn capture_save(&self) -> SaveGame {
        let mut save = SaveGame::new();
        save.scene = self
            .runtime
            .current_scene()
            .map(|scene| scene.to_string())
            .unwrap_or_default();
        save.game_time = self.runtime.time();
        let world = self.simulation.world();
        for (id, key) in world.entity_keys() {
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
            } else if world.has::<CharacterController>(key) {
                // 角色由 KCC 托管，刚体是运动学体；速度真相在 ECS 的 Velocity 上。
                (
                    world
                        .get::<Velocity>(key)
                        .map_or([0.0; 3], |velocity| velocity.linear),
                    [0.0; 3],
                )
            } else {
                ([0.0; 3], [0.0; 3])
            };
            save.entities.push(EntityState {
                id: id.raw(),
                position: transform.position,
                rotation: transform.rotation,
                scale: transform.scale,
                linear_velocity,
                angular_velocity,
                vars: Default::default(),
            });
        }
        self.runtime.write_save_vars(&mut save);
        save
    }

    fn load_game(&mut self, slot: &str) -> Result<SaveApplyReport, String> {
        let save = xgc_store::read_save(self.assets.root(), slot).map_err(|err| err.to_string())?;
        let current = self
            .runtime
            .current_scene()
            .map(|scene| scene.to_string())
            .unwrap_or_default();
        let mut scene_switched = false;
        // 场景不同才切：先切场景再套状态，切场景失败时旧世界与旧变量保持原样。
        if !save.scene.is_empty() && !xgc_script::same_scene_path(&save.scene, &current) {
            self.switch_scene(&save.scene)?;
            scene_switched = true;
        }
        let mut report = self.apply_save(&save);
        report.scene_switched = scene_switched;
        Ok(report)
    }

    fn apply_save(&mut self, save: &SaveGame) -> SaveApplyReport {
        let world = self.simulation.world_mut();
        // 与旧端 `find_entity` 一致：重复 ID 取第一个；XGC 世界本身不变量保证唯一，
        // 但这里仍按首次出现建索引，保证读档按旧规则解析。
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
        self.runtime.apply_save_vars(save);
        self.runtime.retain_save_entities(&live);
        report
    }
}

/// 把存档里的四元数归一化；校验已保证接近单位长度，这里按旧端 `glam` 口径归一。
fn normalized_rotation(rotation: [f32; 4]) -> [f32; 4] {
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
