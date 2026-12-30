//! 场景内的短镜头。帧号指固定模拟步，摄像机和发射器只绑定持久编号。
use super::{Camera, GlobalTransform, ParticleEmitter, World, MAX_PARTICLES_LIMIT};
use serde::{Deserialize, Serialize};
use xgc_base::EntityId;
use xgc_reflect::Component;

#[derive(Default, Clone, Debug, PartialEq, Component)]
#[component(
    id = 0x0507,
    name = "animation.cutscene",
    doc = "一次播放的相机、粒子和事件轨道"
)]
pub struct Cutscene {
    #[field(doc = "以固定步为单位的过场轨道")]
    pub tracks: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraCut {
    pub frame: u32,
    pub camera: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BurstCue {
    pub frame: u32,
    pub emitter: u64,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventCue {
    pub frame: u32,
    pub name: String,
    pub on_skip: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CutsceneTracks {
    pub length: u32,
    pub cameras: Vec<CameraCut>,
    pub bursts: Vec<BurstCue>,
    pub events: Vec<EventCue>,
}

impl CutsceneTracks {
    pub fn parse(text: &str) -> Result<Self, String> {
        ron::from_str(text).map_err(|e| {
            format!(
                "Invalid cutscene data at {}:{}",
                e.position.line, e.position.col
            )
        })
    }
    pub fn encode(&self) -> String {
        ron::ser::to_string(self).expect("过场只包含整数、字符串和开关")
    }
    pub fn camera_at(&self, frame: u32) -> Option<EntityId> {
        self.cameras
            .iter()
            .rev()
            .find(|k| k.frame <= frame)
            .map(|k| EntityId::from_raw(k.camera))
    }
    pub fn validate(&self, world: &World) -> Result<(), String> {
        if self.length == 0 {
            return Err("Length must be at least one frame".into());
        }
        if self.cameras.first().map(|k| k.frame) != Some(0) {
            return Err("Add a camera at frame 0".into());
        }
        if self
            .cameras
            .windows(2)
            .any(|pair| pair[0].frame >= pair[1].frame)
        {
            return Err("Camera cuts must have unique, increasing frame numbers".into());
        }
        if self
            .cameras
            .iter()
            .map(|k| k.frame)
            .chain(self.bursts.iter().map(|k| k.frame))
            .chain(self.events.iter().map(|k| k.frame))
            .any(|f| f >= self.length)
        {
            return Err("Move keys inside the clip or increase its length".into());
        }
        for k in &self.cameras {
            if !world
                .key(EntityId::from_raw(k.camera))
                .is_some_and(|key| world.has::<Camera>(key) && world.has::<GlobalTransform>(key))
            {
                return Err(format!(
                    "Check camera #{} and its world transform",
                    k.camera
                ));
            }
        }
        for k in &self.bursts {
            if !(1..=MAX_PARTICLES_LIMIT).contains(&k.count) {
                return Err(format!("Burst count must be 1 to {MAX_PARTICLES_LIMIT}"));
            }
            if !world.key(EntityId::from_raw(k.emitter)).is_some_and(|key| {
                world.has::<ParticleEmitter>(key) && world.has::<GlobalTransform>(key)
            }) {
                return Err(format!(
                    "Check emitter #{} and its world transform",
                    k.emitter
                ));
            }
        }
        if self.events.iter().any(|e| e.name.trim().is_empty()) {
            return Err("Name each event".into());
        }
        if !self.events.is_sorted_by_key(|e| e.frame) || !self.bursts.is_sorted_by_key(|e| e.frame)
        {
            return Err("Put events and bursts in frame order".into());
        }
        Ok(())
    }
}
