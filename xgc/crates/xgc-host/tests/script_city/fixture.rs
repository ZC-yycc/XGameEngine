//! S4 的脚本、实体顺序与逐行结果检查必须在 CPU 和 GPU 采集间保持一致。
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use xgc_asset::AssetPaths;
use xgc_host::asset_paths;
use xgc_world::{Script, Transform, World, WorldData};

const SCRIPT_PATH: &str = "city.lua";
pub(super) const ENTITIES: usize = 10_000;
pub(super) const WARMUP: usize = 32;
pub(super) const SAMPLES: usize = 240;
pub(super) const BATCH_SOURCE: &str = r#"
local M = {}
local updates = 0
local field = "core.transform.position"

function M.update(batch)
    updates = updates + 1
    local offset = updates * 2
    batch:set_vec3_formula(
        field,
        "linear", 0, 1, 0,
        "constant", updates, 0, 0,
        "modulo", offset, 1, 17
    )
end

return M
"#;

pub(super) struct ScriptCity {
    root: PathBuf,
    pub(super) world_data: WorldData,
    pub(super) initial_hash: u64,
}

impl ScriptCity {
    pub(super) fn new(source: &str) -> Self {
        let mut world = World::new();
        for _ in 0..ENTITIES {
            world.spawn((
                Transform::default(),
                Script {
                    paths: vec![SCRIPT_PATH.into()],
                },
            ));
        }
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("xgc_s4_{}_{nonce}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let city = Self {
            root,
            world_data: world.world_data(),
            initial_hash: world.state_hash(),
        };
        std::fs::write(city.root.join(SCRIPT_PATH), source).unwrap();
        city
    }

    pub(super) fn restore_world(&self) -> World {
        let mut world = World::new();
        world.restore_world_data(&self.world_data).unwrap();
        world
    }

    pub(super) fn assets(&self) -> AssetPaths {
        asset_paths(Some(&self.root), &[])
    }

    pub(super) fn assert_batch(&self, world: &World, updates: usize) {
        // 只有脚本能写该场景，单步应只有一次非空事务，所有实体得到同一个修订号。
        let revision = self.world_data.revision + updates as u64;
        assert_eq!(world.revision(), revision, "第 {updates} 步事务数");
        assert_eq!(world.len(), ENTITIES);
        let mut checked = 0;
        world.for_each::<Transform>(|key, transform| {
            let id = world.entity(key).unwrap();
            let count = updates as f32;
            let expected = [id.raw() as f32, count, (id.raw() % 17) as f32 + count * 2.0];
            assert_eq!(transform.position, expected, "第 {updates} 步实体 {id}");
            assert_eq!(
                world.entity_revision(id),
                Some(revision),
                "实体 {id} 修订号"
            );
            checked += 1;
        });
        assert_eq!(checked, ENTITIES);
    }
}

impl Drop for ScriptCity {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
