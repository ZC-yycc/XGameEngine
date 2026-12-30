//! Windows 原生入口信任检查与 ABI 调用边界。

use std::{
    collections::BTreeMap,
    fs::{self, File},
    mem::size_of,
    path::{Path, PathBuf},
    rc::Rc,
};

use libloading::os::windows::Library;
use windows_sys::Win32::System::LibraryLoader::LOAD_LIBRARY_SEARCH_SYSTEM32;
use xgc_base::{
    open_read_shared, opened_file_location,
    plugin_abi::{
        validate_descriptor, BehaviorFn, DescriptorFn, PluginDescriptorV1, DESCRIPTOR_SYMBOL,
    },
    plugin_metadata::{parse_plugin_metadata, PluginMetadata},
    sha256, sha256_reader,
};
use xgc_reflect::ComponentId;
use xgc_world::ProjectComponents;

use super::{NativePlugins, PluginInput, Program};

/// 对应宿主实际使用的 LOAD_LIBRARY_SEARCH_SYSTEM32。只为静态核对返回系统目录，不试载 DLL。
#[allow(unsafe_code)]
pub fn plugin_system_directory() -> std::io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buffer = vec![0u16; 260];
    loop {
        // SAFETY: 缓冲区提供参数指定数量的可写 UTF-16 单元。空间不足时 API 返回含结尾空字符的所需长度。
        let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        if len == 0 {
            return Err(std::io::Error::last_os_error());
        }
        if len < buffer.len() {
            return Ok(std::ffi::OsString::from_wide(&buffer[..len]).into());
        }
        buffer.resize(len + 1, 0);
    }
}

struct Prepared {
    path: PathBuf,
    // 摘要通过后仍持有只读共享句柄，阻止普通文件写入或删除直至装载完成。
    _file: File,
    metadata: PluginMetadata,
    metadata_sha: [u8; 32],
}

impl Prepared {
    fn new(input: &PluginInput<'_>) -> Result<Self, String> {
        let wrap =
            |message: &dyn std::fmt::Display| format!("DLL {}：{message}", input.library.display());
        let requested = if input.verified_library.is_some() {
            // 项目路径已经取自 Store 的句柄，不能在这里重新解析为另一个文件。
            input.library.to_path_buf()
        } else {
            fs::canonicalize(input.library).map_err(|error| wrap(&error))?
        };
        let metadata = parse_plugin_metadata(input.metadata).map_err(|error| wrap(&error))?;
        let mut file = open_read_shared(&requested).map_err(|error| wrap(&error))?;
        let (path, identity) = opened_file_location(&file).map_err(|error| wrap(&error))?;
        if let Some(verified) = input.verified_library {
            let (verified_path, verified_identity) =
                opened_file_location(verified).map_err(|error| wrap(&error))?;
            if path != verified_path || identity != verified_identity {
                return Err(wrap(&"实际打开的文件路径或身份与已验证的 DLL 不一致"));
            }
        }
        if path != requested || !file.metadata().map_err(|error| wrap(&error))?.is_file() {
            return Err(wrap(&"实际打开的 DLL 不是所请求路径上的普通文件"));
        }
        if sha256_reader(&mut file).map_err(|error| wrap(&error))? != input.library_sha256 {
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
    let mut prepared: Vec<_> = inputs.iter().map(Prepared::new).collect::<Result<_, _>>()?;
    // 所有文件的身份和组件冲突都先检查，避免在明显无效的项目上执行 DLL 初始化。
    let components =
        ProjectComponents::from_plugin_metadata(prepared.iter().map(|dll| &dll.metadata))
            .map_err(|error| error.to_string())?;
    let mut programs = BTreeMap::new();
    // 借用整批准备结果，避免消费首个条目时提前释放它的文件句柄。
    for dll in &mut prepared {
        // SAFETY: Windows 仍按路径装载。调用方保证路径命名空间和依赖可信。
        let call = unsafe { load_program(&dll.path, &dll.metadata_sha) }
            .map_err(|error| format!("DLL {}：{error}", dll.path.display()))?;
        for component in dll.metadata.components.drain(..) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    const NOT_A_DLL: &[u8] = b"not a Windows executable";
    const METADATA: &[u8] = br#"{
        "format_version":1,"plugin_id":"fixture.native","components":[{
            "id":2147483649,"name":"fixture.native","summary":"","fields":[],
            "behavior":{"callback_id":1,"state_len":0,"hooks":{
                "update":{"reads":[],"writes":[]}
            }}
        }]
    }"#;

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    #[allow(unsafe_code)]
    fn checks_open_file_bindings_and_all_components_before_loading_a_batch() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let scratch = Scratch(
            std::env::temp_dir().join(format!("xgc_host_native_{}_{stamp}", std::process::id())),
        );
        fs::create_dir(&scratch.0).unwrap();
        let path = scratch.0.join("verified.dll");
        let copy = scratch.0.join("copy.dll");
        let alias = scratch.0.join("alias.dll");
        fs::write(&path, NOT_A_DLL).unwrap();
        fs::write(&copy, NOT_A_DLL).unwrap();
        fs::hard_link(&path, &alias).unwrap();

        let file = open_read_shared(&path).unwrap();
        let path = path.canonicalize().unwrap();
        let input = PluginInput {
            library: &path,
            library_sha256: sha256(NOT_A_DLL).unwrap(),
            metadata: METADATA,
            verified_library: Some(&file),
        };
        assert_eq!(Prepared::new(&input).unwrap().path, path);
        for wrong_path in [&copy, &alias] {
            let wrong_path = wrong_path.canonicalize().unwrap();
            let different = PluginInput {
                library: &wrong_path,
                ..input
            };
            let error = Prepared::new(&different).err().unwrap();
            assert!(error.contains("已验证"), "{error}");
        }

        let conflict = PluginInput {
            library: &copy,
            verified_library: None,
            ..input
        };
        // SAFETY: 两个文件均为测试自己写入的非 PE 字节，不含可执行代码。
        let error = unsafe { NativePlugins::load_trusted(&[input, conflict]) }
            .err()
            .unwrap();
        assert!(
            error.contains("插件 ID 重复"),
            "必须在尝试装载前拒绝：{error}"
        );
    }
}
