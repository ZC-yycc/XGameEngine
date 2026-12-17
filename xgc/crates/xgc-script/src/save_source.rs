//! 脚本层的存档来源：由宿主注入“槽是否存在 / 列出槽名”的只读回调。
//!
//! `xgc-script` 不依赖 `xgc-store`，脚本层不自己碰文件系统；宿主（`xgc-host`）
//! 用 `xgc_store::{save_exists, list_saves}` 构造这里的来源并注入 `ScriptRuntime`。
//! 这样槽名校验、`Saves/` 目录布局和“存档是否存在”只有一份实现。独立运行时
//! 没有注入来源时按旧端“没有存档上下文”处理：`has_save` 返回 false，
//! `save_slots` 返回空表。

use std::fmt;
use std::rc::Rc;

type Exists = dyn Fn(&str) -> bool;
type List = dyn Fn() -> Vec<String>;

pub struct SaveSource {
    exists: Rc<Exists>,
    list: Rc<List>,
}

impl SaveSource {
    pub fn new(
        exists: impl Fn(&str) -> bool + 'static,
        list: impl Fn() -> Vec<String> + 'static,
    ) -> Self {
        Self {
            exists: Rc::new(exists),
            list: Rc::new(list),
        }
    }

    pub(crate) fn has_save(&self, slot: &str) -> bool {
        (self.exists)(slot)
    }

    pub(crate) fn save_slots(&self) -> Vec<String> {
        (self.list)()
    }
}

impl fmt::Debug for SaveSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("SaveSource").finish()
    }
}
