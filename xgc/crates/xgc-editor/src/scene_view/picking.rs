//! 场景选择和资源放置共用同一条拾取射线。无效区域不产生点击，只有有效射线落空才清空选择。
use super::{flags::SceneFlags, Orbit};
use crate::EditorState;
use xgc_base::EntityId;
use xgc_render::{GpuError, Mat4, PickHit, Renderer};

pub(crate) struct SceneRay {
    pub view: (Mat4, [f32; 3]),
    pub ndc: [f32; 2],
}

impl SceneRay {
    pub(crate) fn new(
        orbit: &Orbit,
        size: [u32; 2],
        origin: [f32; 2],
        extent: [f32; 2],
        position: [f32; 2],
    ) -> Option<Self> {
        if size.contains(&0) || !extent.iter().all(|v| v.is_finite() && *v > 0.) {
            return None;
        }
        let uv: [f32; 2] = std::array::from_fn(|i| (position[i] - origin[i]) / extent[i]);
        if !uv.iter().all(|v| (0.0..=1.0).contains(v)) {
            return None;
        }
        Some(Self {
            view: orbit.view(size),
            ndc: [2. * uv[0] - 1., 1. - 2. * uv[1]],
        })
    }

    pub(crate) fn hit(
        &self,
        state: &EditorState,
        renderer: &mut Renderer,
        flags: &SceneFlags,
    ) -> Result<Option<PickHit>, GpuError> {
        renderer.pick(state.world(), self.view, self.ndc, |id| flags.pickable(id))
    }

    /// 查询出错时不改变现有选择。点击可穿过已禁止拾取的前景，命中后面的物体。
    pub(crate) fn select(
        &self,
        state: &mut EditorState,
        renderer: &mut Renderer,
        flags: &SceneFlags,
    ) -> Result<Option<EntityId>, GpuError> {
        let id = self.hit(state, renderer, flags)?.map(|hit| hit.entity);
        state.select(id);
        Ok(id)
    }
}
