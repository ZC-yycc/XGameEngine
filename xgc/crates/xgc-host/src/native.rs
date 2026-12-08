//! 原生行为由宿主显式启用。普通项目装载不能把磁盘描述当作执行许可。

mod stage;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;

use std::{collections::BTreeMap, path::Path, rc::Rc};

use xgc_base::plugin_abi::BehaviorFn;
use xgc_base::plugin_metadata::{BehaviorComponent, Hook};
use xgc_base::EntityId;
use xgc_world::{ComponentId, ProjectComponents};

use crate::ScriptedRunner;

pub(super) use stage::NativeStage;

impl ScriptedRunner {
    /// 为已经用同一项目目录建立的世界启用可信原生回调；固定步本身不装载 DLL。
    pub fn set_native_plugins(
        &mut self,
        plugins: &NativePlugins,
        log: impl FnMut(NativeLog<'_>) + 'static,
    ) -> Result<(), String> {
        if self.native.is_some() {
            return Err("当前运行会话已经绑定原生插件".into());
        }
        if !plugins.components.matches_world(self.world()) {
            return Err("运行世界的项目组件与原生插件目录不一致".into());
        }
        if !self.fixed_dt().is_finite() || self.fixed_dt() <= 0.0 {
            return Err("原生行为需要有限的正固定步长".into());
        }
        if !plugins.programs.is_empty() {
            self.native = Some(Box::new(NativeStage::new(
                Rc::clone(&plugins.programs),
                Box::new(log),
            )));
        }
        Ok(())
    }
}

/// 由可信调用方选择的 DLL、预期文件摘要和该 DLL 构建时的原始描述字节。
pub struct PluginInput<'a> {
    pub library: &'a Path,
    pub library_sha256: [u8; 32],
    pub metadata: &'a [u8],
}

/// 宿主日志不进入世界字段或确定性哈希。
pub struct NativeLog<'a> {
    pub entity: EntityId,
    pub component: &'a str,
    pub hook: Hook,
    pub message: &'a str,
}

pub struct NativePlugins {
    components: ProjectComponents,
    programs: Rc<BTreeMap<ComponentId, Program>>,
}

impl NativePlugins {
    pub fn components(&self) -> &ProjectComponents {
        &self.components
    }

    /// DLL 尚未显式接入项目目录。此入口只供已选定并授权原生代码的宿主使用。
    ///
    /// # Safety
    /// 调用者须信任这里的原生库、其初始化和依赖代码，以及由它返回的 ABI 函数；
    /// 摘要只校验文件身份，不能把未授权的代码变成可信代码。路径也应由该调用者控制。
    #[allow(unsafe_code)]
    pub unsafe fn load_trusted(inputs: &[PluginInput<'_>]) -> Result<Self, String> {
        #[cfg(windows)]
        {
            // SAFETY: 仅将调用者确认可信的显式路径交给系统加载器。
            unsafe { windows::load(inputs) }
        }
        #[cfg(not(windows))]
        {
            let _ = inputs;
            Err("此原生 DLL 加载器仅支持 Windows".into())
        }
    }
}

struct Program {
    component: BehaviorComponent,
    call: BehaviorFn,
}

type LogSink = dyn FnMut(NativeLog<'_>);
