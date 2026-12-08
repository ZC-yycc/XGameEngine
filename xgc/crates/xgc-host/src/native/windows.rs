//! Windows 原生入口信任检查与 ABI 调用边界。

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::Read,
    mem::size_of,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    rc::Rc,
};

use libloading::os::windows::Library;
use windows_sys::Win32::{
    Storage::FileSystem::FILE_SHARE_READ, System::LibraryLoader::LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use xgc_base::{
    plugin_abi::{
        validate_descriptor, BehaviorFn, DescriptorFn, PluginDescriptorV1, DESCRIPTOR_SYMBOL,
    },
    plugin_metadata::{parse_plugin_metadata, PluginMetadata},
    sha256,
};
use xgc_reflect::{ComponentId, F32Component};
use xgc_world::ProjectComponents;

use super::{NativePlugins, PluginInput, Program};

struct Prepared {
    path: PathBuf,
    // 摘要通过后仍持有只读共享句柄，阻止普通文件写入或删除直至装载完成。
    _file: File,
    metadata: PluginMetadata,
    metadata_sha: [u8; 32],
}

impl Prepared {
    fn new(input: &PluginInput<'_>) -> Result<Self, String> {
        let path = fs::canonicalize(input.library)
            .map_err(|error| format!("DLL {}：{error}", input.library.display()))?;
        let wrap = |message: &dyn std::fmt::Display| format!("DLL {}：{message}", path.display());
        let metadata = parse_plugin_metadata(input.metadata).map_err(|error| wrap(&error))?;
        let mut file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&path)
            .map_err(|error| wrap(&error))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|error| wrap(&error))?;
        if sha256(&bytes).map_err(|error| wrap(&error))? != input.library_sha256 {
            return Err(wrap(&"文件 SHA-256 与预期不一致"));
        }
        let metadata_sha = sha256(input.metadata).map_err(|error| wrap(&error))?;
        Ok(Self {
            path,
            _file: file,
            metadata,
            metadata_sha,
        })
    }
}

#[allow(unsafe_code)]
pub(super) unsafe fn load(inputs: &[PluginInput<'_>]) -> Result<NativePlugins, String> {
    let prepared: Vec<_> = inputs.iter().map(Prepared::new).collect::<Result<_, _>>()?;
    let mut names = BTreeSet::new();
    for dll in &prepared {
        if !names.insert(dll.metadata.plugin_id.as_str()) {
            return Err(format!("插件 ID 重复：{}", dll.metadata.plugin_id));
        }
    }
    // 所有文件的身份和组件冲突都先检查，避免在明显无效的项目上执行 DLL 初始化。
    let definitions = prepared
        .iter()
        .flat_map(|dll| &dll.metadata.components)
        .map(F32Component::from);
    let components = ProjectComponents::new(definitions).map_err(|error| error.to_string())?;
    let mut programs = BTreeMap::new();
    for dll in prepared {
        // SAFETY: 本次加载的所有路径由调用者确认可信。
        let call = unsafe { load_program(&dll.path, &dll.metadata_sha) }
            .map_err(|error| format!("DLL {}：{error}", dll.path.display()))?;
        for component in dll.metadata.components {
            programs.insert(ComponentId(component.id), Program { component, call });
        }
    }
    Ok(NativePlugins {
        components,
        programs: Rc::new(programs),
    })
}

#[allow(unsafe_code)]
unsafe fn load_program(path: &Path, sha: &[u8; 32]) -> Result<BehaviorFn, String> {
    // SAFETY: 显式文件已获信任，依赖不从项目或当前工作目录解析。
    let library = unsafe { Library::load_with_flags(path, LOAD_LIBRARY_SEARCH_SYSTEM32) }
        .map_err(|error| error.to_string())?;
    // DLL 初始化已经执行。即使之后拒绝描述符，也不尝试卸载已运行的原生代码。
    let library = Box::leak(Box::new(library));
    // SAFETY: 被信任 DLL 只在此符号公开该版本入口，宿主保有且初始化所有出参。
    let entry = unsafe { library.get::<DescriptorFn>(DESCRIPTOR_SYMBOL) }
        .map_err(|error| error.to_string())?;
    let mut descriptor = PluginDescriptorV1::default();
    let mut written = 0;
    let status = unsafe {
        entry(
            &mut descriptor,
            size_of::<PluginDescriptorV1>() as u32,
            &mut written,
        )
    };
    validate_descriptor(&descriptor, status, written, sha)
        .map_err(|error| format!("拒绝 V1 描述符：{error:?}"))
}
