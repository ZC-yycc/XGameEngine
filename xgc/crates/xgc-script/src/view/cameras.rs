use xgc_base::EntityId;
use xgc_world::{Camera, Component, GlobalTransform, Value, World};

use super::ScriptView;

#[derive(Clone, Copy, Debug)]
pub(super) struct CameraView {
    id: EntityId,
    camera: Camera,
    has_global_transform: bool,
}

impl ScriptView {
    pub(crate) fn refresh_cameras(&mut self, world: &World) {
        // 只遍历含 Camera 的 archetype，普通实体无需增加一次组件查询。
        self.cameras.clear();
        world.for_each::<Camera>(|key, camera| {
            if let Some(id) = world.entity(key) {
                self.cameras.push(CameraView {
                    id,
                    camera: *camera,
                    has_global_transform: world.get::<GlobalTransform>(key).is_some(),
                });
            }
        });
        self.cameras.sort_unstable_by_key(|row| row.id);
    }

    pub(crate) fn active_camera(&self) -> Option<EntityId> {
        self.cameras.iter().fold(None, |selected, row| {
            if row
                .camera
                .prefers_active(row.id, row.has_global_transform, selected)
            {
                Some(row.id)
            } else {
                selected
            }
        })
    }

    pub(crate) fn camera_fov(&self, id: EntityId) -> Option<f32> {
        self.camera_index(id)
            .map(|index| self.cameras[index].camera.fov_y_deg)
    }

    pub(crate) fn switch_camera(
        &mut self,
        target: EntityId,
        mut enqueue: impl FnMut(EntityId, bool),
    ) {
        if self
            .camera_index(target)
            .is_none_or(|index| !self.cameras[index].has_global_transform)
        {
            return;
        }
        for index in 0..self.cameras.len() {
            let row = self.cameras[index];
            let active = row.id == target;
            if row.camera.active != active {
                self.set_camera(
                    index,
                    Camera {
                        active,
                        ..row.camera
                    },
                );
                enqueue(row.id, active);
            }
        }
    }

    pub(super) fn stage_camera_field(&mut self, id: EntityId, field: &str, value: &Value) {
        if !matches!(field, "active" | "fov_y_deg") {
            return;
        }
        let Some(index) = self.camera_index(id) else {
            return;
        };
        let before = self.cameras[index].camera;
        let mut after = before;
        if after.set_field(field, value).is_ok() && after != before {
            self.set_camera(index, after);
        }
    }

    fn camera_index(&self, id: EntityId) -> Option<usize> {
        self.cameras.binary_search_by_key(&id, |row| row.id).ok()
    }

    fn set_camera(&mut self, index: usize, camera: Camera) {
        let row = &mut self.cameras[index];
        if let Some(checkpoint) = &mut self.mount_checkpoint {
            // 初始化期间不会刷新行序。同一相机只记录首次写入前的值。
            if !checkpoint.cameras.iter().any(|(saved, _)| *saved == index) {
                checkpoint.cameras.push((index, row.camera));
            }
        }
        row.camera = camera;
    }

    pub(super) fn restore_cameras(&mut self, saved: Vec<(usize, Camera)>) {
        for (index, camera) in saved {
            self.cameras[index].camera = camera;
        }
    }
}
