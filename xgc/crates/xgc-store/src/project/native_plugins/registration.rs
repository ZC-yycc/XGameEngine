//! 工程内登记只发布摘要和组件定义。把新草稿世界完整构造成功后才允许写入清单。
use super::super::{write_manifest, ProjectManifest};
use super::{
    project_parent, verify_files, NativePluginDeclaration, PluginFile, ProjectSession,
    VerifiedNativePlugin,
};
use crate::{Result, StoreError};
use xgc_world::{World, WorldData};

impl ProjectSession {
    /// 只允许查看项目内的文件。预览的导入表与描述必须取自同一对经摘要复核的句柄。
    pub fn review_native_pair(
        &self,
        metadata: &str,
        library: &str,
    ) -> Result<(NativePluginDeclaration, VerifiedNativePlugin)> {
        let root = self.root().canonicalize()?;
        let digest = |field, path: &str| -> Result<String> {
            let source = PluginFile {
                field,
                path,
                sha256: "",
            };
            let file = source.open(&root)?.file;
            if field == "metadata"
                && file.metadata()?.len()
                    > xgc_base::plugin_metadata::MAX_PLUGIN_METADATA_BYTES as u64
            {
                return Err(source.invalid("", "插件描述文件超出 64 KiB"));
            }
            let bytes = xgc_base::sha256_reader(file)?;
            Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
        };
        let d = NativePluginDeclaration {
            metadata: metadata.into(),
            library: library.into(),
            metadata_sha256: digest("metadata", metadata)?,
            library_sha256: digest("library", library)?,
        };
        let mut declarations = self.manifest.native_plugins.clone();
        declarations.push(d.clone());
        super::validate_declarations(&declarations)?;
        let mut files = verify_files(&root, &declarations, |_, file| Ok(file))?;
        Ok((d, files.pop().expect("至少包含待登记项")))
    }

    /// 不覆盖其他窗口已提交的配置。两组只读句柄跨过原子替换，登记不携带任何运行许可。
    pub fn register_native_plugin(
        &mut self,
        declaration: &NativePluginDeclaration,
        draft: &WorldData,
    ) -> Result<World> {
        let (_lock, current) = self.lock_current_project()?;
        self.check_configuration(&current.manifest)?;
        let mut next = current.manifest;
        next.native_plugins.push(declaration.clone());
        self.publish_plugins(next, &current.bytes, draft)
    }

    pub(in crate::project) fn publish_plugins(
        &mut self,
        next: ProjectManifest,
        original: &[u8],
        draft: &WorldData,
    ) -> Result<World> {
        next.validate()?;
        let (components, _files) =
            super::load_components(project_parent(&self.manifest_path), &next)?;
        let mut world = components
            .as_ref()
            .map_or_else(World::new, |c| c.create_world());
        world
            .restore_world_data(draft)
            .map_err(StoreError::Format)?;
        write_manifest(&self.manifest_path, &next, Some(original))?;
        self.manifest = next;
        self.components = components.map(std::sync::Arc::new);
        Ok(world)
    }
}
