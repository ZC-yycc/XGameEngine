//! 当前模型候选独占播放时钟与投影。选择、刷新或离开时不能把上一份预览的操作投递给新模型。
use super::{EditorState, EntityId, Picker, Preview, Selection};
use crate::assets_ops::geometry::{self, DEFAULT_PITCH, DEFAULT_YAW, HEIGHT, WIDTH};
use std::{sync::Arc, time::Duration};
use xgc_render::{model_matrix, transform_point, AnimationClip, Bounds, ImageData, Mesh};
use xgc_world::GlobalTransform;

const STALE: &str = "Model preview changed. Select the model again.";

#[derive(Clone)]
pub struct Handle(Arc<()>);

pub(super) struct Session {
    owner: Handle,
    clip: Option<usize>,
    seconds: f64,
    last: Option<Duration>,
    yaw: f32,
    pitch: f32,
    pose: Option<GlobalTransform>,
    frame: Option<Frame>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            owner: Handle(Arc::new(())),
            clip: None,
            seconds: 0.,
            last: None,
            yaw: DEFAULT_YAW,
            pitch: DEFAULT_PITCH,
            pose: None,
            frame: None,
        }
    }
}

impl Selection {
    pub fn model_preview(&self) -> Option<Handle> {
        Some(self.candidate.as_ref()?.model.as_ref()?.owner.clone())
    }
}

impl Picker {
    /// 隐藏保留选择、视角和当前帧，断开旧窗口排队的时钟和拖动。
    pub fn hide(&self, state: &mut EditorState) -> Result<(), &'static str> {
        if let Some(session) = self
            .active(state)?
            .candidate
            .as_mut()
            .and_then(|c| c.model.as_mut())
        {
            session.last = None;
            Arc::make_mut(&mut session.owner.0);
        }
        Ok(())
    }
}

/// 只借用已解码的网格和当前候选的预览状态，不持有可写场景。
pub struct View<'a> {
    mesh: &'a Mesh,
    session: &'a mut Session,
    entity: Option<EntityId>,
}

impl Handle {
    pub fn view<'a>(&self, state: &'a mut EditorState) -> Result<View<'a>, &'static str> {
        let selection = state.resource_selection().ok_or(STALE)?;
        let entity = selection.target().entity();
        let pose = entity.and_then(|id| {
            let world = state.world();
            let mut pose = *world.get::<GlobalTransform>(world.key(id)?)?;
            // 保留旋转与缩放。世界平移不改变尺寸，先去掉它也避免远离原点时丢失精度。
            pose.position = [0.; 3];
            Some(pose)
        });
        let candidate = state
            .resource_picker
            .as_deref_mut()
            .and_then(|s| s.candidate.as_mut())
            .ok_or(STALE)?;
        let session = candidate
            .model
            .as_deref_mut()
            .filter(|s| Arc::ptr_eq(&s.owner.0, &self.0))
            .ok_or(STALE)?;
        let Ok(Preview::Model(mesh)) = &candidate.preview else {
            return Err(STALE);
        };
        if pose != session.pose {
            session.frame = None;
            session.pose = pose;
        }
        Ok(View {
            mesh,
            session,
            entity,
        })
    }
}

impl View<'_> {
    pub fn mesh(&self) -> &Mesh {
        self.mesh
    }

    pub fn clips(&self) -> &[AnimationClip] {
        self.mesh
            .animations
            .as_ref()
            .map_or(&[], |a| a.clips.as_slice())
    }

    /// 渲染采样按名称查找，重名时不能让两个按钮都播放第一段。
    pub fn playable(&self, index: usize) -> Result<(), &'static str> {
        let clips = self.clips();
        let clip = clips.get(index).ok_or("Clip unavailable.")?;
        if clip.name.trim().is_empty() || clips.iter().filter(|c| c.name == clip.name).count() != 1
        {
            return Err("Requires a unique clip name.");
        }
        if !clip.duration.is_finite()
            || clip.duration <= 0.
            || (self.mesh.skin.is_none() && (self.mesh.morph.is_none() || clip.weights.is_empty()))
        {
            return Err("No playable skin or morph track.");
        }
        Ok(())
    }

    pub fn selected(&self) -> Option<usize> {
        self.session.clip
    }

    pub fn time(&self) -> f32 {
        self.session.seconds as f32
    }

    pub fn playing(&self) -> bool {
        self.session.last.is_some()
    }

    pub fn choose(&mut self, index: Option<usize>) -> Result<(), &'static str> {
        if let Some(i) = index {
            self.playable(i)?;
        }
        if index != self.selected() {
            self.session.clip = index;
            self.session.seconds = 0.;
            self.pause();
            self.session.frame = None;
        }
        Ok(())
    }

    pub fn play(&mut self, now: Duration) -> Result<(), &'static str> {
        self.selected().ok_or("Select a clip to preview.")?;
        self.session.last.get_or_insert(now);
        Ok(())
    }

    pub fn pause(&mut self) {
        self.session.last = None;
    }

    /// 手动拖到末尾时保留最后一帧，只有正向播放时循环。
    pub fn scrub(&mut self, seconds: f32) -> Result<(), &'static str> {
        let index = self.selected().ok_or("Select a clip to preview.")?;
        if !seconds.is_finite() {
            return Err("Enter a finite time.");
        }
        let next = seconds.clamp(0., self.clips()[index].duration);
        self.pause();
        self.set_time(f64::from(next));
        Ok(())
    }

    fn set_time(&mut self, seconds: f64) -> bool {
        let changed = self.time() != seconds as f32;
        self.session.seconds = seconds;
        if changed {
            self.session.frame = None;
        }
        changed
    }

    pub fn tick(&mut self, now: Duration) -> bool {
        let (Some(index), Some(last)) = (self.selected(), self.session.last) else {
            return false;
        };
        if now <= last {
            return false;
        }
        let length = f64::from(self.clips()[index].duration);
        let next = (self.session.seconds + (now - last).as_secs_f64()).rem_euclid(length);
        self.session.last = Some(now);
        self.set_time(next)
    }

    pub fn orbit(&mut self, delta: [f32; 2]) -> Result<(), &'static str> {
        if !delta.iter().all(|v| v.is_finite()) {
            return Err("Invalid orbit movement.");
        }
        if delta != [0.; 2] {
            self.session.yaw = (self.session.yaw + delta[0] * 0.018) % std::f32::consts::TAU;
            self.session.pitch = (self.session.pitch + delta[1] * 0.018).clamp(-1.55, 1.55);
            self.session.frame = None;
        }
        Ok(())
    }

    pub fn frame(&mut self) -> &Frame {
        let sample = self
            .mesh
            .animations
            .as_ref()
            .and_then(|a| a.clips.get(self.selected()?))
            .map(|clip| (clip.name.as_str(), self.time()));
        let session = &mut *self.session;
        let pose = session.pose;
        let angles = [session.yaw, session.pitch];
        let entity = self.entity;
        let mesh = self.mesh;
        session
            .frame
            .get_or_insert_with(|| Frame::render(mesh, sample, entity, pose, angles))
    }
}

pub struct Frame {
    pub image: ImageData,
    pub local: Bounds,
    pub entity: Option<EntityId>,
    /// 有绑定对象但缺少世界变换时不提供目标尺寸。
    pub transformed: Option<Bounds>,
    pub clip_unavailable: bool,
    scale: f32,
}

impl Frame {
    fn render(
        mesh: &Mesh,
        sample: Option<(&str, f32)>,
        entity: Option<EntityId>,
        pose: Option<GlobalTransform>,
        [yaw, pitch]: [f32; 2],
    ) -> Self {
        let sampled = mesh.preview_positions(sample);
        let clip_unavailable = sampled.is_none();
        let mut points = sampled.unwrap_or_else(|| geometry::rest_pose(mesh));
        let local = geometry::bounds(mesh, &points);
        let transformed = pose.map(|transform| {
            if transform == GlobalTransform::default() {
                return local;
            }
            let matrix = model_matrix(&transform);
            for p in points.to_mut() {
                let [x, y, z, _] = transform_point(matrix, [p[0], p[1], p[2], 1.]);
                *p = [x, y, z];
            }
            geometry::bounds(mesh, &points)
        });
        let (image, scale) = geometry::project::<WIDTH, HEIGHT>(mesh, &points, yaw, pitch);
        Self {
            image,
            local,
            entity,
            transformed,
            clip_unavailable,
            scale,
        }
    }

    /// 依据实际显示宽度取不超过可用长度的 1、2、5 倍刻度，返回米数和屏幕长度。
    pub fn ruler(&self, width: f32, available: f32) -> Option<(f32, f32)> {
        let scale = self.scale * width / self.image.width as f32;
        if !scale.is_finite() || scale <= 0. || !available.is_finite() || available <= 0. {
            return None;
        }
        let limit = available.min(width) / scale;
        let base = 10f32.powf(limit.log10().floor());
        let meters = base
            * if limit >= 5. * base {
                5.
            } else if limit >= 2. * base {
                2.
            } else {
                1.
            };
        (meters.is_finite() && meters > 0.).then_some((meters, meters * scale))
    }
}
