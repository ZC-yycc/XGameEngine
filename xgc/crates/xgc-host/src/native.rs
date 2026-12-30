//! 原生行为由宿主显式启用。普通项目装载不能把磁盘描述当作执行许可。

mod methods;
mod stage;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::plugin_system_directory;

use std::{collections::BTreeMap, fs::File, path::Path, rc::Rc};

use xgc_base::plugin_abi::BehaviorFn;
use xgc_base::plugin_metadata::{BehaviorComponent, Hook, NativePluginDeclaration};
use xgc_base::EntityId;
use xgc_store::{
    check_native_plugin_grants, NativePluginGrant, ProjectSession, VerifiedNativePlugin,
};
use xgc_world::{ComponentId, ProjectComponents};

use crate::ScriptedRunner;

pub(super) use stage::NativeStage;

/// 本次启动者显式认可的二进制与原始描述摘要，不能从项目或游戏包自行取得。
#[derive(Clone, Copy, Default)]
pub struct NativePluginTrust<'a>(&'a [NativePluginGrant]);

impl<'a> NativePluginTrust<'a> {
    /// # Safety
    /// 调用者须信任命中的 DLL、其初始化、依赖、ABI 代码及路径命名空间。
    /// 文件摘要只证明身份。不得用未经调用者明确授权的清单或外来输入构造许可。
    #[allow(unsafe_code)]
    pub unsafe fn from_explicit_grants(grants: &'a [NativePluginGrant]) -> Self {
        Self(grants)
    }

    /// 只核对启动者授予的摘要集合，不打开文件或运行原生代码。
    pub fn check(self, declarations: &[NativePluginDeclaration]) -> Result<(), String> {
        check_native_plugin_grants(declarations, self.0).map_err(|err| err.to_string())
    }

    /// 为只读排查给出同一匹配器的声明序号和计数。
    pub fn review(
        self,
        declarations: &[NativePluginDeclaration],
    ) -> Result<xgc_store::project::NativeGrantReport, String> {
        xgc_store::project::NativeGrantReport::inspect(declarations, self.0)
            .map_err(|e| e.to_string())
    }

    pub fn attach_project(
        self,
        runner: &mut ScriptedRunner,
        session: &ProjectSession,
    ) -> Result<(), String> {
        if self.0.is_empty() && session.manifest().native_plugins.is_empty() {
            return Ok(());
        }
        let files = session
            .verified_native_plugins(self.0)
            .map_err(|err| format!("授权项目原生插件失败：{err}"))?;
        Self::attach_verified(runner, &files)
    }

    pub(super) fn attach_cooked(
        self,
        runner: &mut ScriptedRunner,
        declarations: &[NativePluginDeclaration],
        files: &[VerifiedNativePlugin],
    ) -> Result<(), String> {
        self.check(declarations)
            .map_err(|err| format!("授权 cooked 原生插件失败：{err}"))?;
        Self::attach_verified(runner, files)
    }

    #[allow(unsafe_code)]
    fn attach_verified(
        runner: &mut ScriptedRunner,
        files: &[VerifiedNativePlugin],
    ) -> Result<(), String> {
        if files.is_empty() {
            return Ok(());
        }
        let inputs: Vec<_> = files
            .iter()
            .map(|file| PluginInput {
                library: file.library_path(),
                library_sha256: file.library_sha256(),
                metadata: file.metadata_bytes(),
                verified_library: Some(file.library_file()),
            })
            .collect();
        // SAFETY: 两个入口均已完整匹配启动者的授权，Store 句柄仍保护整批核验字节。
        let plugins = unsafe { NativePlugins::load_trusted(&inputs) }
            .map_err(|err| format!("装载原生插件失败：{err}"))?;
        runner.set_native_plugins(&plugins, |event| {
            eprintln!(
                "native: {} entity={} hook={:?} {}",
                event.component, event.entity, event.hook, event.message
            );
        })
    }
}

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
    /// 项目交接应传 Store 验证过的句柄和它的最终路径，便于复核同一文件。
    /// `None` 仅用于调用方直接选择可信 DLL 路径的独立装载。
    pub verified_library: Option<&'a File>,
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

    /// 只供已选定并授权原生代码的宿主使用。整批文件和组件目录预检通过后才装载 DLL。
    ///
    /// # Safety
    /// 调用者须信任这里的原生库、其初始化和依赖代码，以及由它返回的 ABI 函数。
    /// 文件句柄和摘要只用于验证交接，不能替代授权。Windows 仍按路径装载，
    /// 调用者必须控制该路径的命名空间并信任运行环境。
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
