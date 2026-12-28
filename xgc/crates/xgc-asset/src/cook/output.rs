//! 普通包和增量共用同一批已解析的源字节。只在决定写入位置时区分产物，
//! 避免先生成全量包再删减，或由另一套逻辑重算场景和插件的依赖。

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use xgc_base::scene_catalog::SceneFile;

use super::manifest::{file_entry, seal, verify_manifest, write_manifest};
use super::publish::{PackTarget, Staging};
use super::{delta, CookManifest, CookedFile, SourceFile};

pub(super) struct PackageWriter<'a> {
    target: &'a PackTarget,
    staging: Staging,
    known: Option<BTreeSet<String>>,
}

impl<'a> PackageWriter<'a> {
    pub(super) fn new(target: &'a PackTarget) -> Result<Self, String> {
        let staging = target.staging()?;
        fs::create_dir(staging.package()).map_err(|err| format!("创建组包目录失败：{err}"))?;
        let known = target
            .delta_base
            .as_ref()
            .map(|base| base.files.iter().map(|file| file.hash.clone()).collect());
        Ok(Self {
            target,
            staging,
            known,
        })
    }

    fn destination(&mut self, file: &CookedFile) -> Option<PathBuf> {
        let package = self.staging.package();
        match &mut self.known {
            None => Some(package.join(&file.path)),
            Some(known) => known
                .insert(file.hash.clone())
                .then(|| package.join(delta::blob(file))),
        }
    }

    pub(super) fn assets(
        &mut self,
        files: &[SourceFile],
        manifest: &mut CookManifest,
    ) -> Result<(), String> {
        for file in files {
            manifest
                .files
                .push(self.asset(&file.relative, &file.read()?)?);
        }
        Ok(())
    }

    pub(super) fn asset(&mut self, relative: &str, bytes: &[u8]) -> Result<CookedFile, String> {
        let file = CookedFile::from_bytes(relative, bytes);
        if let Some(path) = self.destination(&file) {
            write_file(&path, bytes)?;
        }
        Ok(file)
    }

    pub(super) fn world(
        &mut self,
        scene: &SceneFile,
        write_world: &mut impl FnMut(&SceneFile, &Path) -> Result<(), String>,
    ) -> Result<CookedFile, String> {
        // XGCB 只有在执行宿主的编码、反解和构造检查后才能决定是否复用。
        let root = if self.known.is_some() {
            self.staging.worlds()
        } else {
            self.staging.package()
        };
        let path = root.join(&scene.world);
        ensure_parent(&path)?;
        write_world(scene, &path)?;
        let file = file_entry(&root, &scene.world)?;
        if self.known.is_some() {
            if let Some(dest) = self.destination(&file) {
                ensure_parent(&dest)?;
                fs::rename(&path, &dest).map_err(|e| format!("移动增量世界失败：{e}"))?;
            } else {
                fs::remove_file(&path).map_err(|e| format!("回收临时世界失败：{e}"))?;
            }
        }
        Ok(file)
    }

    pub(super) fn release(self, manifest: &mut CookManifest) -> Result<Option<String>, String> {
        seal(manifest)?;
        if let Some(base) = &self.target.delta_base {
            delta::write(&self.staging.package(), base, manifest)?;
        } else {
            finish_package(&self.staging, manifest)?;
        }
        self.target.release(&self.staging, None)
    }
}

fn ensure_parent(path: &Path) -> Result<(), String> {
    let parent = path.parent().expect("组包路径已校验");
    fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))
}

pub(super) fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    ensure_parent(path)?;
    fs::write(path, bytes).map_err(|err| format!("写入 {} 失败：{err}", path.display()))
}

pub(super) fn finish_package(staging: &Staging, manifest: &CookManifest) -> Result<(), String> {
    let package = staging.package();
    write_manifest(&package, manifest)?;
    let readback = verify_manifest(&package).map_err(|errors| errors.join("\n"))?;
    if readback.as_ref() != Some(manifest) {
        return Err("回读的 cook.json 与暂存清单不同".into());
    }
    Ok(())
}
