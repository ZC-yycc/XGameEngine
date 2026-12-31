//! 同目录组包与发布。稳定的 previous 只由随旧包移动的空目录标记认领。

use std::ffi::OsString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use xgc_base::path::normalize_project_relative;

use crate::is_link;

use super::manifest::{
    check_package_entries, read_manifest, read_manifest_file, verify_files, CookContent,
    CookManifest, MANIFEST,
};
use super::publisher::PublisherProof;

#[cfg(test)]
mod crash;

const LOCK: &str = ".xgc-pack.lock";
const STAGING_PREFIX: &str = ".xgc-pack-staging-";
const PREVIOUS_PREFIX: &str = ".xgc-pack-previous-";
pub(super) const MARKER: &str = ".xgc-pack-transaction";

pub struct PackTarget {
    pub(super) validate_surfaces: Option<super::SurfaceValidator>,
    pub(super) source: PathBuf,
    pub(super) output: PathBuf,
    previous: PathBuf,
    playable: bool,
    pub(super) delta_base: Option<Box<CookManifest>>,
}

impl PackTarget {
    /// 烹制只传递本次即将写包的原文，验证器由拥有真实着色器布局的渲染模块提供。
    pub fn with_surface_validation(mut self, check: super::SurfaceValidator) -> Self {
        self.validate_surfaces = Some(check);
        self
    }

    /// 先恢复上一事务，即使之后读取场景或组包出错，正式包也应可用。
    pub fn prepare(source: &Path, inputs: &[&Path], output: &Path) -> Result<Self, String> {
        Self::prepare_for(source, inputs, output, true, None)
    }

    /// 发送端只持有接收端的清单，不能依赖它旁边恰好有基包正文。
    pub fn prepare_delta(
        source: &Path,
        inputs: &[&Path],
        output: &Path,
        base: &Path,
    ) -> Result<Self, String> {
        Self::prepare_for(source, inputs, output, true, Some(base))
    }

    pub(super) fn prepare_assets(
        source: &Path,
        output: &Path,
        base: Option<&Path>,
    ) -> Result<Self, String> {
        Self::prepare_for(source, &[], output, false, base)
    }

    pub(super) fn prepare_for(
        source: &Path,
        inputs: &[&Path],
        output: &Path,
        playable: bool,
        base: Option<&Path>,
    ) -> Result<Self, String> {
        if source.as_os_str().is_empty() {
            return Err("项目根不是目录".into());
        }
        let source = resolve_path(source)?;
        let inputs = inputs
            .iter()
            .map(|path| resolve_path(path))
            .collect::<Result<Vec<_>, _>>()?;
        let output = output_path(output)?;
        let parent = output.parent().expect("输出路径已校验");
        protect_source(&source, &inputs, &output)?;
        // 传输目录只新建。不可误认成正式包，更不能为了准备传输而清理旧包的事务。
        if let Some(path) = base {
            let base = read_manifest_file(path)?
                .ok_or_else(|| format!("找不到基包清单：{}", path.display()))?;
            if is_playable(&base) != playable {
                return Err("增量基包和目标必须同为资产包或同为可运行包".into());
            }
            if metadata(&output)?.is_some() || within(&output, &source) {
                return Err("增量输出须为源目录外的全新目录".into());
            }
            reject_nested_package(&output)?;
            return Ok(Self {
                source,
                previous: previous_path(&output)?,
                output,
                playable,
                delta_base: Some(Box::new(base)),
                validate_surfaces: None,
            });
        }
        let lock = directory_exists(parent)?
            .then(|| lock(parent))
            .transpose()?;
        // 持锁查看现有输出，避免另一发布进程恰好把它移走。
        let output = if directory_exists(&output)? {
            fs::canonicalize(&output).map_err(at(&output))?
        } else {
            output
        };
        let previous = previous_path(&output)?;
        protect_source(&source, &inputs, &output)?;
        protect_source(&source, &inputs, &previous)?;
        let target = Self {
            source,
            output,
            previous,
            playable,
            delta_base: None,
            validate_surfaces: None,
        };
        if lock.is_some() {
            let _ = target.recover_locked()?;
        }
        Ok(target)
    }

    /// 仅在现有包、运行配置与源文件仍一致时复用整个输出，避免写入暂存文件。
    pub(super) fn reuse_verified(
        &self,
        matches: impl FnOnce(&CookManifest) -> Result<bool, String>,
    ) -> Result<Option<CookManifest>, String> {
        if self.delta_base.is_some() || !directory_exists(self.parent())? {
            return Ok(None);
        }
        let _lock = lock(self.parent())?;
        let Some(manifest) = self.recover_locked()? else {
            return Ok(None);
        };
        if matches(&manifest)? && verify_files(&self.output, &manifest).is_ok() {
            Ok(Some(manifest))
        } else {
            Ok(None)
        }
    }

    pub(super) fn staging(&self) -> Result<Staging, String> {
        let parent = self.parent();
        fs::create_dir_all(parent).map_err(at(parent))?;
        Staging::new(parent)
    }

    pub(super) fn release(
        &self,
        staging: &Staging,
        expected_base: Option<&str>,
    ) -> Result<Option<String>, String> {
        let _lock = lock(self.parent())?;
        if self.delta_base.is_some() {
            if metadata(&self.output)?.is_some() {
                return Err(conflict(&self.output));
            }
            fs::rename(staging.package(), &self.output).map_err(at(&self.output))?;
            return Ok(None);
        }
        let current = self.recover_locked()?;
        // 原地应用时，构建暂存目录期间可能有另一个发布者抢先完成。禁止覆盖它的新版本。
        if let Some(expected) = expected_base {
            if current.as_ref().map(|m| m.signature.as_str()) != Some(expected) {
                return Err("增量应用期间基包已更换".into());
            }
        }
        let replace = directory_exists(&self.output)?;
        if replace {
            let marker = self.output.join(MARKER);
            fs::create_dir(&marker).map_err(at(&marker))?;
            #[cfg(test)]
            crash::checkpoint("marked");
            if let Err(err) = fs::rename(&self.output, &self.previous) {
                return Err(clear_after_error(&self.output, at(&self.output)(err)));
            }
            #[cfg(test)]
            crash::checkpoint("moved");
        }
        if let Err(err) = fs::rename(staging.package(), &self.output) {
            let publish_error = at(&self.output)(err);
            if replace {
                if let Err(err) = fs::rename(&self.previous, &self.output) {
                    return Err(format!(
                        "{publish_error}；回退失败：{err}；旧包保留在 {}",
                        self.previous.display()
                    ));
                }
                return Err(clear_after_error(&self.output, publish_error));
            }
            return Err(publish_error);
        }
        // 新包已经就位。旧包先移出稳定事务路径，递归清理才可中断。
        #[cfg(test)]
        crash::checkpoint("published");
        let warning = replace
            .then(|| staging.retire(&self.previous).err())
            .flatten()
            .map(|err| format!("发布成功，但旧包清理失败：{err}"));
        #[cfg(test)]
        crash::checkpoint("retired");
        Ok(warning)
    }

    fn parent(&self) -> &Path {
        self.output.parent().expect("输出路径已校验")
    }

    fn recover_locked(&self) -> Result<Option<CookManifest>, String> {
        recover_locked(
            &self.output,
            &self.previous,
            Recovery::Publishing {
                playable: self.playable,
            },
        )
    }
}

enum Recovery<'a> {
    Publishing { playable: bool },
    Standalone(Option<&'a PublisherProof>),
}

/// 发布机或传输目录已经不可用时，接收端只凭本地正式包和随旧包移动的标记恢复。
pub fn recover_package(
    output: &Path,
    proof: Option<&PublisherProof>,
) -> Result<CookManifest, String> {
    let output = output_path(output)?;
    reject_nested_package(&output)?;
    let parent = output.parent().expect("输出路径已校验");
    let _lock = lock(parent)?;
    let previous = previous_path(&output)?;
    recover_locked(&output, &previous, Recovery::Standalone(proof))?
        .ok_or_else(|| format!("没有可恢复的包：{}", output.display()))
}

fn is_playable(manifest: &CookManifest) -> bool {
    matches!(manifest.content, CookContent::Playable { .. })
}

fn recover_locked(
    output: &Path,
    previous: &Path,
    mode: Recovery<'_>,
) -> Result<Option<CookManifest>, String> {
    let has_output = directory_exists(output)?;
    let has_previous = directory_exists(previous)?;
    let marked = has_output && marker_exists(output)?;
    if has_previous && (marked || !marker_exists(previous)?) {
        return Err(conflict(previous));
    }

    // 只有构建允许以空目录起步。独立恢复必须交付完整包，不能把空占位报为成功。
    let expected = match mode {
        Recovery::Publishing { playable } => Some(playable),
        Recovery::Standalone(_) => None,
    };
    let current = if has_output {
        checked_package(output, expected.is_some() && !has_previous, expected)?
    } else {
        None
    };
    let old = if has_previous {
        let kind = expected.or_else(|| current.as_ref().map(is_playable));
        checked_package(previous, has_output || expected.is_some(), kind)?
    } else {
        None
    };

    // 正式路径一旦就位就已提交。签名只能认证将要保留的版本，不能借旧签名删掉新包。
    let dir = if has_output { output } else { previous };
    let survivor = current.as_ref().or(old.as_ref());
    if let Recovery::Standalone(proof) = mode {
        if let (Some(proof), Some(manifest)) = (proof, survivor) {
            proof.verify(manifest)?;
        }
        if has_output && has_previous {
            verify_package(previous, old.as_ref())?;
        }
    }
    if has_previous || expected.is_none() {
        verify_package(dir, survivor)?;
    }
    if has_previous && has_output {
        Staging::new(output.parent().expect("输出路径已校验"))?.retire(previous)?;
    } else if has_previous {
        fs::rename(previous, output).map_err(at(previous))?;
        clear_marker(output)?;
    } else if marked {
        clear_marker(output)?;
    }
    Ok(current.or(old))
}

fn checked_package(
    dir: &Path,
    allow_placeholder: bool,
    playable: Option<bool>,
) -> Result<Option<CookManifest>, String> {
    if let Some(manifest) = read_manifest(dir)? {
        if playable.is_some_and(|expected| is_playable(&manifest) != expected) {
            return Err(conflict(dir));
        }
        check_package_entries(dir, &manifest)?;
        return Ok(Some(manifest));
    }
    if allow_placeholder {
        let mut entries = fs::read_dir(dir).map_err(at(dir))?;
        match entries.next().transpose().map_err(at(dir))? {
            None => return Ok(None),
            Some(entry)
                if entry.file_name() == MARKER
                    && marker_exists(dir)?
                    && entries.next().transpose().map_err(at(dir))?.is_none() =>
            {
                return Ok(None);
            }
            _ => {}
        }
    }
    Err(conflict(dir))
}

fn verify_package(dir: &Path, manifest: Option<&CookManifest>) -> Result<(), String> {
    if let Some(manifest) = manifest {
        verify_files(dir, manifest).map_err(|errors| errors.join("\n"))?;
    }
    Ok(())
}

pub(super) struct Staging(PathBuf);

impl Staging {
    pub(super) fn new(parent: &Path) -> Result<Self, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let path = parent.join(format!(
                "{STAGING_PREFIX}{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => {
                    let marker = path.join(MARKER);
                    if let Err(err) = fs::create_dir(&marker) {
                        let _ = fs::remove_dir(&path);
                        return Err(at(&marker)(err));
                    }
                    return Ok(Self(path));
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(at(&path)(err)),
            }
        }
    }

    pub(super) fn package(&self) -> PathBuf {
        self.0.join("package")
    }

    pub(super) fn worlds(&self) -> PathBuf {
        self.0.join("worlds")
    }

    pub(super) fn retire(&self, previous: &Path) -> Result<(), String> {
        fs::rename(previous, self.0.join("previous")).map_err(at(previous))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if directory_exists(&self.0) == Ok(true) && marker_exists(&self.0) == Ok(true) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

pub(super) fn lock(parent: &Path) -> Result<File, String> {
    let path = parent.join(LOCK);
    if metadata(&path)?.is_some_and(|meta| !meta.is_file() || is_link(&meta)) {
        return Err(conflict(&path));
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(at(&path))?;
    // 只关闭句柄，不能删除锁文件，否则等待者与新发布者可能持有不同的锁。
    file.lock().map_err(at(&path))?;
    Ok(file)
}

pub(super) fn marker_exists(release: &Path) -> Result<bool, String> {
    let marker = release.join(MARKER);
    if !directory_exists(&marker)? {
        return Ok(false);
    }
    if fs::read_dir(&marker)
        .map_err(at(&marker))?
        .next()
        .transpose()
        .map_err(at(&marker))?
        .is_some()
    {
        return Err(conflict(&marker));
    }
    Ok(true)
}

fn output_name(path: &Path) -> Result<&str, String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|&name| normalize_project_relative(name).as_deref() == Ok(name))
        .filter(|&name| {
            !internal_name(name)
                && ![LOCK, MARKER]
                    .iter()
                    .any(|reserved| name.eq_ignore_ascii_case(reserved))
        })
        .ok_or_else(|| conflict(path))
}

pub(super) fn output_path(path: &Path) -> Result<PathBuf, String> {
    let name = output_name(path)?;
    let parent = resolve_path(path.parent().unwrap_or(Path::new(".")))?;
    Ok(parent.join(name))
}

pub(super) fn reject_nested_package(output: &Path) -> Result<(), String> {
    for dir in output.ancestors().skip(1) {
        if metadata(&dir.join(MANIFEST))?.is_some()
            || metadata(&dir.join(super::delta::HEADER))?.is_some()
            || super::game::contains_game(dir)?
        {
            return Err(format!("输出不能写入包目录内部：{}", output.display()));
        }
    }
    Ok(())
}

fn previous_path(output: &Path) -> Result<PathBuf, String> {
    let mut name = OsString::from(PREVIOUS_PREFIX);
    name.push(output_name(output)?);
    Ok(output.with_file_name(name))
}

fn protect_source(source: &Path, inputs: &[PathBuf], output: &Path) -> Result<(), String> {
    if within(source, output) || inputs.iter().any(|input| within(input, output)) {
        return Err(format!("发布路径覆盖源项目或世界：{}", output.display()));
    }
    Ok(())
}

fn clear_marker(path: &Path) -> Result<(), String> {
    let marker = path.join(MARKER);
    fs::remove_dir(&marker).map_err(at(&marker))
}

fn clear_after_error(path: &Path, error: String) -> String {
    match clear_marker(path) {
        Ok(()) => error,
        Err(err) => format!("{error}；清理事务标记失败：{err}"),
    }
}

pub(super) fn directory_exists(path: &Path) -> Result<bool, String> {
    match metadata(path)? {
        None => Ok(false),
        Some(meta) if meta.is_dir() && !is_link(&meta) => Ok(true),
        Some(_) => Err(conflict(path)),
    }
}

pub(super) fn metadata(path: &Path) -> Result<Option<Metadata>, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(at(path)(err)),
    }
}

/// 解析不存在的输出的最近祖先，源路径比较在创建目录前完成。
pub(super) fn resolve_path(path: &Path) -> Result<PathBuf, String> {
    let path = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    match fs::canonicalize(path) {
        Ok(resolved) => Ok(resolved),
        Err(err) if err.kind() == io::ErrorKind::NotFound && metadata(path)?.is_none() => {
            let name = path.file_name().ok_or_else(|| at(path)(err))?;
            Ok(resolve_path(path.parent().unwrap_or(Path::new(".")))?.join(name))
        }
        Err(err) => Err(at(path)(err)),
    }
}

pub(super) fn within(path: &Path, dir: &Path) -> bool {
    #[cfg(windows)]
    {
        let path = path.to_string_lossy().to_lowercase();
        let dir = dir.to_string_lossy().to_lowercase();
        Path::new(&path).starts_with(Path::new(&dir))
    }
    #[cfg(not(windows))]
    path.starts_with(dir)
}

pub(super) fn internal_directory(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(internal_name)
}

fn internal_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with(STAGING_PREFIX) || name.starts_with(PREVIOUS_PREFIX)
}

pub(super) fn conflict(path: &Path) -> String {
    format!("发布路径冲突，保留现有内容：{}", path.display())
}

fn at(path: &Path) -> impl FnOnce(io::Error) -> String + '_ {
    move |err| format!("{}：{err}", path.display())
}

#[test]
fn in_place_delta_cannot_replace_a_newer_concurrent_release() {
    use super::{cook_project, verify_manifest};

    // 用两次持锁的间隙精确构造时序，避免靠大文件或 sleep 猜哪个线程先发布。
    let root = Staging::new(&std::env::temp_dir()).unwrap();
    let source = root.0.join("source");
    fs::create_dir(&source).unwrap();
    let asset = source.join("a.lua");
    let out = root.package();
    fs::write(&asset, b"base").unwrap();
    let base = cook_project(&source, &out).unwrap();
    let pending = PackTarget::prepare_assets(&source, &out, None).unwrap();
    let staging = pending.staging().unwrap();
    fs::write(&asset, b"pending").unwrap();
    cook_project(&source, &staging.package()).unwrap();
    fs::write(&asset, b"other").unwrap();
    let other = cook_project(&source, &out).unwrap();

    let error = pending
        .release(&staging, Some(&base.signature))
        .unwrap_err();
    assert!(error.contains("基包已更换"), "{error}");
    assert_eq!(verify_manifest(&out).unwrap(), Some(other));
    assert!(!pending.previous.exists());
}
