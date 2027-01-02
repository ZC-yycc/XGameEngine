//! 相机取景只借用创作世界。检查镜头时不切游戏机位，不向编辑视图注入预览的时序历史。
use super::*;
use crate::{authoring::SceneToken, native::Viewport, scene_view::lens::Lens};
use std::sync::Arc;
use xgc_base::EntityId;
use xgc_render::{Renderer, SceneView};
use xgc_ui::{
    draw::{DrawList, Rect},
    layout::{Pixels, Theme},
    visual::ViewportPaint,
};
use xgc_world::{Camera, SceneEnvironment, World};
mod controls;
#[cfg(test)]
mod tests;
mod wire;
pub(super) use controls::{InspectorTools, Overlay};

const ASPECTS: [(&str, [u32; 2]); 4] = [
    ("16:9", [1280, 720]),
    ("4:3", [960, 720]),
    ("1:1", [720, 720]),
    ("9:16", [720, 1280]),
];

pub(super) fn camera(world: &World, id: EntityId) -> Option<&Camera> {
    world.get(world.key(id)?)
}

struct Stamp {
    edit: Arc<()>,
    id: EntityId,
    lens: Lens,
    revision: u64,
    environment: SceneEnvironment,
}

struct Picture {
    renderer: Renderer,
    target: Viewport,
    stamp: Option<Stamp>,
}

impl ViewportPaint for Picture {
    fn paint<'a>(&'a self, list: &mut DrawList<'a>, area: Pixels, theme: Theme) {
        let [x, y] = area.min.map(|n| n as f32);
        let [w, h] = area.size().map(|n| n as f32);
        let [a, b] = self.target.size().map(|n| n as f32);
        let fit = (w / a).min(h / b);
        let start = [
            x + ((w - a * fit) * 0.5).round(),
            y + ((h - b * fit) * 0.5).round(),
        ];
        list.rect(area, theme.colors.canvas);
        list.viewport(
            Rect {
                min: start,
                max: [start[0] + (a * fit).round(), start[1] + (b * fit).round()],
            },
            self.target.image(),
        );
    }
}

#[derive(Default)]
pub(super) struct Scene {
    pub texture: Option<Viewport>,
    pub edges: Vec<wire::Edge>,
}

impl ViewportPaint for Scene {
    fn paint<'a>(&'a self, list: &mut DrawList<'a>, area: Pixels, theme: Theme) {
        let Some(v) = &self.texture else { return };
        list.viewport(area, v.image());
        for edge in &self.edges {
            let [a, b] = edge.map(|p| {
                std::array::from_fn(|i| area.min[i] as f32 + p[i] * area.size()[i] as f32)
            });
            list.line(a, b, 3., theme.colors.canvas);
            list.line(a, b, 1.5, theme.colors.focus);
        }
    }
}

#[derive(Default)]
pub(super) struct Preview {
    source: Option<SceneToken>,
    pinned: Option<EntityId>,
    hidden: Option<EntityId>,
    aspect: usize,
    picture: Option<Picture>,
    error: Option<String>,
}

impl Preview {
    #[cfg(test)]
    pub(super) fn texture(&self) -> Option<&Viewport> {
        self.picture.as_ref().map(|p| &p.target)
    }

    pub fn target(&self, state: &EditorState) -> Option<EntityId> {
        if state.is_playing()
            || self
                .source
                .as_ref()
                .is_some_and(|v| v.check(state).is_err())
        {
            return None;
        }
        self.pinned
            .or_else(|| state.selected().filter(|id| Some(*id) != self.hidden))
            .filter(|&id| camera(state.world(), id).is_some())
    }

    pub fn sync(&mut self, state: &EditorState) -> Option<EntityId> {
        if self.source.as_ref().is_none_or(|s| s.check(state).is_err()) {
            *self = Self {
                source: Some(state.scene_context.clone()),
                ..Default::default()
            };
        }
        if !state.is_playing() {
            self.pinned = self
                .pinned
                .filter(|&id| camera(state.world(), id).is_some());
            self.hidden = self
                .hidden
                .filter(|&id| camera(state.world(), id).is_some());
        }
        let target = self.target(state);
        if target.is_none() {
            self.picture = None;
            self.error = None;
        }
        target
    }

    fn size(&self) -> [u32; 2] {
        ASPECTS[self.aspect].1
    }

    /// 检查同修订号的撤销分支、未提交的拖动和独立环境光变更。仅成功提交后才记录缓存。
    fn render(
        &mut self,
        state: &EditorState,
        world: &World,
        gpu: &GpuContext,
        painter: &Painter,
        id: EntityId,
        lens: Lens,
    ) -> Result<(), String> {
        let size = self.size();
        let draft = !std::ptr::eq(world, state.world());
        let picture = match self.picture.as_mut() {
            Some(p) => p,
            None => self.picture.insert(Picture {
                renderer: native::viewport_renderer(state, gpu),
                target: Viewport::new(gpu, painter, size)?,
                stamp: None,
            }),
        };
        if !draft
            && picture.target.size() == size
            && picture.stamp.as_ref().is_some_and(|s| {
                s.id == id
                    && s.lens == lens
                    && s.revision == world.revision()
                    && s.environment == *world.environment()
                    && Arc::ptr_eq(&s.edit, &state.edit_context)
            })
        {
            return Ok(());
        }
        picture.stamp = None;
        picture.target.resize(gpu, painter, size)?;
        picture.renderer.reset_taa_history();
        picture
            .renderer
            .render_view(
                gpu,
                world,
                SceneView::new(picture.target.texture(), lens.view),
            )
            .map_err(|e| e.to_string())?;
        if !draft {
            picture.stamp = Some(Stamp {
                edit: state.edit_context.clone(),
                id,
                lens,
                revision: world.revision(),
                environment: world.environment().clone(),
            });
        }
        Ok(())
    }

    pub fn prepare(
        &mut self,
        state: &EditorState,
        world: &World,
        gpu: &GpuContext,
        painter: &Painter,
        scene: &mut Scene,
        view: xgc_render::Mat4,
    ) {
        scene.edges.clear();
        let Some(id) = self.target(state) else { return };
        self.error = match Lens::read(world, id, self.size()) {
            Err(message) => Some(message.to_string()),
            Ok(lens) => {
                wire::frustum(lens, view, &mut scene.edges);
                self.render(state, world, gpu, painter, id, lens).err()
            }
        };
        if self.error.is_some() {
            self.picture = None;
        }
    }
}
