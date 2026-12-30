//! 帧末混音由所有宿主共用，无头运行也能读取确定性的 PCM。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use xgc_asset::AssetPaths;
use xgc_base::{EntityId, EntityKey};
use xgc_script::ScriptRuntime;
use xgc_sim::{decode_wav, AudioClip, BusMonitor, SoftwareMixer};
use xgc_world::{AudioCommand, AudioSource, World};

pub const AUDIO_SAMPLE_RATE: u32 = 48_000;

pub(crate) struct AudioStage {
    assets: AssetPaths,
    clips: HashMap<String, Option<Arc<AudioClip>>>,
    mixer: SoftwareMixer,
    autoplayed: HashSet<EntityId>,
    pending_sources: Vec<(EntityId, EntityKey)>,
    samples: Vec<f32>,
    monitor: Option<Box<BusMonitor>>,
}

impl AudioStage {
    pub(crate) fn new(assets: AssetPaths, fixed_dt: f32) -> Self {
        Self {
            assets,
            clips: HashMap::new(),
            mixer: SoftwareMixer::new(AUDIO_SAMPLE_RATE),
            monitor: None,
            autoplayed: HashSet::new(),
            pending_sources: Vec::new(),
            samples: vec![0.0; (AUDIO_SAMPLE_RATE as f32 * fixed_dt).round() as usize],
        }
    }

    pub(crate) fn update(
        &mut self,
        runtime: &mut ScriptRuntime,
        world: &World,
        volume: u8,
        paused: bool,
    ) {
        runtime.finish_audio_frame(world.audio_mixer(), |mix, listener, commands| {
            self.mixer.set_mix(mix);
            let position = listener
                .map(|pose| pose.position)
                .or_else(|| world.audio_listener_position());
            self.mixer
                .set_listener_position(position.unwrap_or([0.0; 3]));
            for command in commands {
                match command {
                    AudioCommand::Play(sound) => {
                        if let Some(clip) = self.clip(&sound.clip) {
                            self.mixer.play(clip, sound);
                        }
                    }
                    AudioCommand::PlayUi(sound) => {
                        if let Some(clip) = self.clip(&sound.clip) {
                            self.mixer.play_ui(clip, sound);
                        }
                    }
                    AudioCommand::PauseMix { gain, seconds } => {
                        self.mixer.set_pause_mix(gain, seconds)
                    }
                    AudioCommand::StopClip(clip) => self.mixer.stop_clip(&clip),
                    AudioCommand::StopAll => self.mixer.stop_all(),
                }
            }
        });
        // 执行本步开头的暂停状态。菜单回调的恢复请求从下一步起生效。
        self.mixer.set_game_paused(paused);
        if !paused {
            self.sync_autoplay(world);
        }
        self.mixer
            .mix_into_monitored(&mut self.samples, self.monitor.as_deref_mut());
        // 玩家音量作用在最终 PCM 上。脚本和场景仍独立控制主总线、声部与分组。
        if volume != 100 {
            let gain = f32::from(volume) / 100.;
            for sample in self
                .samples
                .iter_mut()
                .chain(self.monitor.iter_mut().flat_map(|m| &mut m.output))
            {
                *sample *= gain;
            }
        }
    }

    fn sync_autoplay(&mut self, world: &World) {
        self.mixer.sync_emitters(world);
        self.autoplayed.retain(|&id| {
            world
                .key(id)
                .is_some_and(|key| world.get::<AudioSource>(key).is_some())
        });
        world.for_each::<AudioSource>(|key, source| {
            if !source.autoplay || source.clip.is_empty() {
                return;
            }
            let id = world.entity(key).expect("查询返回存活实体");
            if self.autoplayed.insert(id) {
                self.pending_sources.push((id, key));
            }
        });
        // 声部按加入顺序累加。回收槽位或更换 archetype 都不应改变同帧的入队顺序。
        self.pending_sources.sort_unstable_by_key(|&(id, _)| id);
        for index in 0..self.pending_sources.len() {
            let (id, key) = self.pending_sources[index];
            let source = world.get::<AudioSource>(key).expect("刚收集的声源");
            if let Some(clip) = self.clip(&source.clip) {
                let sound = source.play_sound(world.audio_emitter_position(key));
                self.mixer.play_emitter(clip, sound, id);
            }
        }
        self.pending_sources.clear();
    }

    fn clip(&mut self, reference: &str) -> Option<Arc<AudioClip>> {
        if let Some(clip) = self.clips.get(reference) {
            return clip.clone();
        }
        let clip = match self
            .assets
            .resolve(reference)
            .map_err(|err| err.to_string())
            .and_then(|path| decode_wav(&path, &self.assets.read_file(&path)?))
        {
            Ok(clip) => Some(Arc::new(clip)),
            Err(err) => {
                eprintln!("audio: 读取 {reference} 失败：{err}");
                None
            }
        };
        self.clips.insert(reference.to_string(), clip.clone());
        clip
    }

    pub(crate) fn samples(&self) -> &[f32] {
        &self.samples
    }

    pub(crate) fn monitor(&self) -> Option<&BusMonitor> {
        self.monitor.as_deref().filter(|m| !m.output.is_empty())
    }

    pub(crate) fn listen(&mut self, audible: Option<[bool; 4]>) -> bool {
        if self.monitor.as_ref().map(|m| m.audible) == audible {
            return false;
        }
        self.monitor = audible.map(|audible| {
            Box::new(BusMonitor {
                audible,
                ..Default::default()
            })
        });
        true
    }

    pub(crate) fn clear_samples(&mut self) {
        self.samples.fill(0.0);
        if let Some(m) = &mut self.monitor {
            m.output.clear();
        }
    }

    pub(crate) fn reset_scene(&mut self) {
        self.monitor = None;
        self.mixer.reset_scene();
        self.autoplayed.clear();
        self.pending_sources.clear();
        self.clear_samples();
    }
}
