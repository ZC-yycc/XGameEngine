//! 创作视图使用完整层级。折叠、筛选和改变选择都不能改变已经隔离的范围。
use crate::{scene_ops::views::View, EditorState};
use xgc_base::EntityId;
use xgc_render::{GpuError, GpuResource, Renderer, SceneView};
use xgc_world::{MeshRenderer, UiElement};

#[cfg(test)]
mod pixels;
#[cfg(test)]
mod tests;

impl EditorState {
    fn scene_roots(&self) -> Result<Vec<EntityId>, String> {
        if self.is_playing() {
            return Err("Stop Play before changing scene visibility.".into());
        }
        let world = self.world();
        let roots = world.selection_roots(&self.selection())?;
        if roots.iter().any(|&id| {
            world
                .key(id)
                .is_none_or(|key| world.has::<UiElement>(key) && !world.has::<MeshRenderer>(key))
        }) {
            return Err("Select scene objects. Edit HUD elements on the UI canvas.".into());
        }
        Ok(roots)
    }

    /// 即使已清空选区也能退出；进入时至少有一个可见的根。
    pub fn toggle_scene_isolation(&mut self) -> Result<bool, String> {
        self.with_scene_view(|state, view| {
            if view.flags().isolating() {
                view.isolate(Vec::new());
                return Ok(false);
            }
            let roots = state.scene_roots()?;
            if roots.iter().all(|id| view.flags().hidden().contains(id)) {
                return Err("Show a selected branch before isolating it.".into());
            }
            view.isolate(roots);
            Ok(true)
        })
        .ok_or("Stop Play before isolating objects.")?
    }

    pub fn selection_picking_locked(&mut self) -> Result<bool, String> {
        let roots = self.scene_roots()?;
        let view = self
            .scene_view()
            .ok_or("Stop Play before changing picking.")?;
        Ok(roots.iter().all(|&id| view.flags().locally_locked(id)))
    }

    /// 菜单只改独立根的本地开关。解除父级锁时不能顺带解除子级原有的锁。
    pub fn set_selection_picking_locked(&mut self, locked: bool) -> Result<(), String> {
        let roots = self.scene_roots()?;
        let view = self
            .scene_view()
            .ok_or("Stop Play before changing picking.")?;
        view.lock_roots(&roots, locked);
        Ok(())
    }

    pub fn frame_scene_selection(&mut self) -> Result<(), String> {
        self.scene_roots()?;
        self.with_scene_view(|state, view| view.orbit.focus_selection(state))
            .ok_or_else(|| "Stop Play before framing objects.".into())
    }
}

impl View {
    /// 复用渲染器的观察视口。编辑器筛选与着色只送到 Scene，Game 仍由项目相机绘制。
    pub fn scene_frame<'a>(
        &'a mut self,
        state: &EditorState,
        renderer: &mut Renderer,
        target: &'a GpuResource,
    ) -> Result<SceneView<'a>, GpuError> {
        let texture = target
            .as_texture()
            .ok_or_else(|| GpuError::UnsupportedUsage("Scene texture".into()))?;
        let size = [texture.width(), texture.height()];
        self.apply_scene_focus(state, renderer, size)?;
        let mut scene = SceneView::new(texture, self.orbit.view(size));
        scene.selected = state.selected();
        scene.shading = self.orbit.shading;
        let hidden = self.flags().hidden();
        scene.hidden = (!hidden.is_empty()).then_some(hidden);
        Ok(scene)
    }
}
