//! 坐标草稿属于当前场景。用户只确认看过的预览，取消或更换来源后排队的事件失效。
use super::{ground, position, Point, Preview};
use crate::{
    scene_view::{flags::SceneFlags, picking::SceneRay},
    workspace_input::Drag,
    EditorState,
};
use std::{path::Path, sync::Arc};
use xgc_base::EntityId;
use xgc_render::Renderer;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Exact,
    Click,
    Drag,
}

pub struct Placement {
    path: String,
    xyz: [String; 3],
    active: Option<Preview>,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            path: String::new(),
            xyz: std::array::from_fn(|_| "0".into()),
            active: None,
        }
    }
}

impl Placement {
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn coordinates(&self) -> &[String; 3] {
        &self.xyz
    }

    pub fn preview(&self) -> Option<&Preview> {
        self.active.as_ref()
    }

    pub(crate) fn interrupt(&mut self) {
        self.active = None;
    }
}

impl EditorState {
    pub fn placement(&self) -> &Placement {
        &self.placement
    }

    pub fn edit_placement_path(&mut self, path: String) {
        if self.placement.path != path {
            self.placement.interrupt();
            self.placement.path = path;
        }
    }

    pub fn preview_placement(
        &mut self,
        mode: Mode,
        renderer: Option<&mut Renderer>,
    ) -> Result<Action, &'static str> {
        self.placement.interrupt();
        if mode != Mode::Exact && renderer.is_none() {
            return Err("Open Scene to place a prefab.");
        }
        let preview = Preview::new(self, self.placement.path.trim(), mode, renderer)?;
        let action = preview.action();
        self.placement.active = Some(preview);
        Ok(action)
    }
}

/// 一个场景中的悬停和松手都从当前射线计算，拾取失败不当作地面。
pub struct Surface<'a> {
    pub renderer: &'a mut Renderer,
    pub flags: &'a SceneFlags,
    pub grid: Option<f32>,
}

#[derive(Debug, PartialEq)]
pub struct Target {
    pub entity: Option<EntityId>,
    pub contact: Point,
    pub root: Point,
}

const EXPIRED: &str = "Placement ended. Preview the prefab again.";

#[derive(Clone)]
pub struct Action(pub(super) Arc<()>);

impl Action {
    pub fn view<'a>(&self, state: &'a EditorState) -> Result<&'a Preview, &'static str> {
        state
            .placement
            .preview()
            .filter(|p| Arc::ptr_eq(&self.0, &p.action.0))
            .ok_or(EXPIRED)
    }

    pub fn cancel(&self, state: &mut EditorState) -> Result<(), &'static str> {
        self.view(state)?;
        state.placement.interrupt();
        Ok(())
    }

    pub fn edit_coordinates(
        &self,
        state: &mut EditorState,
        xyz: [String; 3],
    ) -> Result<(), &'static str> {
        if self.view(state)?.mode != Mode::Exact {
            return Err("Use precise placement to edit coordinates.");
        }
        state.placement.xyz = xyz;
        Ok(())
    }

    pub fn commit(&self, state: &mut EditorState) -> Result<EntityId, String> {
        if self.view(state)?.mode != Mode::Exact {
            return Err("Choose a location in Scene.".into());
        }
        let root =
            position(&state.placement.xyz).ok_or("Enter a finite number for each coordinate.")?;
        Self::submit(state, root)
    }

    /// 来源变化或读盘失败后也必须重新预览，不能把第二次确认交给换过的文件。
    fn submit(state: &mut EditorState, root: Point) -> Result<EntityId, String> {
        let preview = state.placement.active.take().ok_or(EXPIRED)?;
        let path = state.placement.path.clone();
        state.place_prefab(Path::new(path.trim()), Some(root), Some(&preview.prefab))
    }

    pub fn target(
        &self,
        state: &EditorState,
        ray: &SceneRay,
        surface: &mut Surface<'_>,
    ) -> Result<Option<Target>, &'static str> {
        let preview = self.view(state)?;
        if preview.mode == Mode::Exact {
            return Err("Enter the root coordinates.");
        }
        let hit = ray
            .hit(state, surface.renderer, surface.flags)
            .map_err(|_| "Cannot pick this surface.")?;
        let (point, entity) = match hit {
            Some(hit) => (hit.position, Some(hit.entity)),
            None => match ground(ray.view.0, ray.ndc) {
                Some(point) => (point, None),
                None => return Ok(None),
            },
        };
        let (contact, root) = preview.surface(point, surface.grid);
        if !root.into_iter().all(f32::is_finite) {
            return Err("Invalid placement position.");
        }
        Ok(Some(Target {
            entity,
            contact,
            root,
        }))
    }

    /// 点击放置要从可用的场景区域按下主键。卡片拖动在开始时已捕获主键。
    pub fn press_primary(
        &self,
        state: &mut EditorState,
        ray: Option<&SceneRay>,
    ) -> Result<(), &'static str> {
        if self.view(state)?.mode != Mode::Click {
            return Err("Select click placement first.");
        }
        state.placement.active.as_mut().ok_or(EXPIRED)?.captured = ray.is_some();
        Ok(())
    }

    /// 仅接受本次捕获后的输入。遮挡、越界或无有效射线时由窗口返回 None。
    pub fn drag(
        &self,
        state: &mut EditorState,
        event: Drag,
        surface: &mut Surface<'_>,
        ray_at: impl FnOnce([f32; 2]) -> Option<SceneRay>,
    ) -> Result<Option<EntityId>, String> {
        let preview = self.view(state)?;
        if preview.mode == Mode::Exact {
            return Err("Use precise placement to confirm this preview.".into());
        }
        let point = match event {
            Drag::Held => return Ok(None),
            Drag::Release(point) if preview.captured => point,
            Drag::Release(_) => return Ok(None),
            Drag::Cancel => {
                self.cancel(state)?;
                return Ok(None);
            }
        };
        let target = match ray_at(point) {
            Some(ray) => self.target(state, &ray, surface),
            None => Ok(None),
        };
        match target {
            Ok(Some(hit)) => Self::submit(state, hit.root).map(Some),
            Ok(None) => {
                self.cancel(state)?;
                Ok(None)
            }
            Err(reason) => {
                self.cancel(state)?;
                Err(reason.into())
            }
        }
    }
}
