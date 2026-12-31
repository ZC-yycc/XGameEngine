//! 关卡由宿主提供文件来源，切换时机由共享固定步统一掌握。

use std::cell::Ref;
use std::rc::Rc;

use xgc_base::scene_catalog::{SceneCatalog, SceneFile};
use xgc_render::MeshCache;
use xgc_world::WorldData;

use crate::ScriptedRunner;

type LoadScene = dyn Fn(&SceneFile) -> Result<WorldData, String>;

pub(super) struct SceneSource {
    pub(super) watermark: u64,
    catalog: Rc<SceneCatalog>,
    load: Box<LoadScene>,
}

impl ScriptedRunner {
    /// 项目水位以下的 ID 已属于磁盘世界，Play 中的临时实体从水位以上分配。
    pub fn set_scene_source(
        &mut self,
        catalog: SceneCatalog,
        current_scene: String,
        next_entity_id: u64,
        load: impl Fn(&SceneFile) -> Result<WorldData, String> + 'static,
    ) {
        let catalog = Rc::new(catalog);
        let world = self.simulation.world_mut();
        let additional = next_entity_id.saturating_sub(world.next_entity_id().raw());
        world.reserve_entity_ids(additional);
        self.runtime
            .set_scene_context(catalog.clone(), current_scene);
        self.scenes = Some(SceneSource {
            watermark: next_entity_id,
            catalog,
            load: Box::new(load),
        });
    }

    pub fn current_scene(&self) -> Option<Ref<'_, str>> {
        self.runtime.current_scene()
    }

    /// 窗口按代际清除音频队列与画面历史，同一路径重开也算一次切关。
    pub fn scene_generation(&self) -> u64 {
        self.scene_generation
    }

    pub(super) fn switch_scene(&mut self, path: &str) -> Result<(), String> {
        let source = self
            .scenes
            .as_ref()
            .ok_or_else(|| "当前会话没有场景目录".to_string())?;
        let file = source
            .catalog
            .find_scene(path)
            .map_err(|err| err.to_string())?
            .ok_or_else(|| "场景没有登记".to_string())?;
        let mut data = (source.load)(file)?;
        // 回到旧关卡也不能把会话内已经分配过的 ID 再交给新实体。
        data.next_id = data.next_id.max(self.world().next_entity_id().raw());
        // 先验证新目录和首个邻域。坏目录不能退休仍在运行的场景。
        let incoming = crate::cells::CellStream::prepare_transition(
            &self.assets,
            self.world(),
            &data,
            source.watermark,
        )?;
        let runtime = &mut self.runtime;
        let native = &mut self.native;
        let mut unload_cursor = data.next_id;
        self.simulation.replace_scene(&data, |previous| {
            unload_cursor = runtime.complete_scene_switch(previous, path.to_owned());
            if let Some(native) = native {
                native.retire_world(previous);
            }
        })?;
        let world = self.simulation.world_mut();
        // 卸载生成物随旧场景丢弃，它们已交给脚本的 ID 不再发放。
        world.reserve_entity_ids(unload_cursor.saturating_sub(world.next_entity_id().raw()));
        self.particles.clear();
        self.cells = incoming;
        self.cells_initialized = true;
        if let Some(stream) = &mut self.cells {
            stream.bind_prepared(world);
            self.try_commit_cells()?;
        }
        self.audio.reset_scene();
        let mut meshes = MeshCache::with_assets(self.assets.clone());
        self.root_motion = meshes.root_motion_library(self.world());
        self.scene_generation += 1;
        Ok(())
    }
}
