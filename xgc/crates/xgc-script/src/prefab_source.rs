//! 脚本层的预制体资产来源：由宿主注入读取回调，复用宿主唯一一份预制体装载规则。
//!
//! `xgc-script` 不依赖 `xgc-store`（crate 依赖方向固定），所以脚本层不自己解析
//! 预制体文件；真实宿主（`xgc-host`）用 `ProjectPrefabs` 构造这里的来源并注入
//! `ScriptRuntime`，测试可直接注入内存载荷。这样路径归一、变体来源识别与
//! `resolve_prefab` 调用仍只有宿主那一份实现，不会在 Lua API 里另抄一套。

use std::fmt;
use std::rc::Rc;

use xgc_world::{Registry, WorldData};

type Loader = dyn Fn(&str) -> Result<(WorldData, String), String>;

pub struct PrefabSource {
    registry: Registry,
    load: Rc<Loader>,
}

impl PrefabSource {
    pub fn new(
        registry: Registry,
        load: impl Fn(&str) -> Result<(WorldData, String), String> + 'static,
    ) -> Self {
        Self {
            registry,
            load: Rc::new(load),
        }
    }

    pub(crate) fn registry(&self) -> &Registry {
        &self.registry
    }

    pub(crate) fn load(&self, path: &str) -> Result<(WorldData, String), String> {
        (self.load)(path)
    }
}

impl fmt::Debug for PrefabSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("PrefabSource").finish()
    }
}
