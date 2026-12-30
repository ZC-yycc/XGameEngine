//! 过场只接管活动机位。角色输入与通关结算由游戏脚本根据播放状态决定。
use super::ScriptedRunner;
use std::collections::BTreeMap;
use xgc_base::EntityId;
use xgc_script::{CutsceneRequest, CutsceneStatus};
use xgc_world::{Camera, Cutscene, CutsceneTracks, World};

pub(super) struct Playback {
    id: EntityId,
    tracks: CutsceneTracks,
    frame: u32,
    cameras: BTreeMap<EntityId, bool>,
}
impl Playback {
    fn new(world: &World, id: EntityId) -> Result<Self, String> {
        let clip = world
            .key(id)
            .and_then(|k| world.get::<Cutscene>(k))
            .ok_or_else(|| format!("Missing cutscene #{}", id.raw()))?;
        let tracks = CutsceneTracks::parse(&clip.tracks)?;
        tracks.validate(world)?;
        Ok(Self {
            id,
            tracks,
            frame: 0,
            cameras: BTreeMap::new(),
        })
    }

    fn show(&mut self, world: &mut World, active: EntityId) {
        world.for_each::<Camera>(|key, camera| {
            if let Some(id) = world.entity(key) {
                self.cameras.entry(id).or_insert(camera.active);
            }
        });
        for &id in self.cameras.keys() {
            let Some(key) = world.key(id) else { continue };
            if let Some(camera) = world.get_mut::<Camera>(key) {
                camera.active = id == active;
            }
        }
    }

    fn restore(self, world: &mut World) {
        for (id, active) in self.cameras {
            let Some(key) = world.key(id) else { continue };
            if let Some(camera) = world.get_mut::<Camera>(key) {
                camera.active = active;
            }
        }
    }
}

impl ScriptedRunner {
    pub(super) fn clear_cutscene(&mut self) {
        if let Some(c) = self.cutscene.take() {
            c.restore(self.simulation.world_mut());
        }
        self.runtime.take_cutscene_request();
        self.runtime.set_cutscene_status(None);
    }

    pub(super) fn advance_cutscene(&mut self) -> Result<(), String> {
        let request = self.runtime.take_cutscene_request();
        if let Some(CutsceneRequest::Play(id)) = request {
            self.cutscene = Some(Box::new(Playback::new(self.world(), id)?));
        }
        let Some(cut) = self.cutscene.as_mut() else {
            self.runtime.set_cutscene_status(None);
            return Ok(());
        };
        let world = self.simulation.world_mut();
        let frame = cut.frame;
        let skipped = request == Some(CutsceneRequest::Skip);
        let finished = skipped || frame >= cut.tracks.length;
        // 跳过只补尚未经过并明确勾选的通知。既不补发粒子，也不重复上一步已经交给游戏的奖励。
        let events = cut
            .tracks
            .events
            .iter()
            .filter(|key| {
                if skipped {
                    key.frame >= frame && key.on_skip
                } else {
                    key.frame == frame
                }
            })
            .map(|key| key.name.clone())
            .collect();
        let status = CutsceneStatus {
            id: cut.id,
            frame,
            finished,
            skipped,
            events,
        };
        if finished {
            self.cutscene.take().unwrap().restore(world);
        } else {
            if !world.key(cut.id).is_some_and(|k| world.has::<Cutscene>(k)) {
                return Err("The playing cutscene was removed".into());
            }
            cut.tracks.validate(world)?;
            let camera = cut
                .tracks
                .camera_at(frame)
                .ok_or("Add a camera at frame 0")?;
            cut.show(world, camera);
            for k in cut.tracks.bursts.iter().filter(|k| k.frame == frame) {
                self.particles
                    .request_burst(EntityId::from_raw(k.emitter), k.count);
            }
            cut.frame += 1;
        }
        self.runtime.set_cutscene_status(Some(status));
        Ok(())
    }
}
