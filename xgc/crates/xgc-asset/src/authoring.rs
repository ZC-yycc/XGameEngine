//! 创作工具共用的只读工程目录边界与资产身份。浏览、预览和确认时按同一规则复查。
use crate::AssetCatalog;
use std::path::Path;
use xgc_base::path::normalize_project_relative;

/// 选择后文件或父目录仍可能被换成链接，预览和提交前重新检查。
pub fn visible_file(root: &Path, relative: &str) -> bool {
    if normalize_project_relative(relative).ok().as_deref() != Some(relative) {
        return false;
    }
    let (dir, name) = relative.rsplit_once('/').unwrap_or(("", relative));
    !name.starts_with('.')
        && (dir.is_empty() || plain_directory(root, dir))
        && root
            .join(relative)
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && !is_hidden_or_link(&m))
}

pub fn plain_directory(root: &Path, relative: &str) -> bool {
    let mut path = root.to_path_buf();
    for part in relative.split('/') {
        if part.starts_with('.') {
            return false;
        }
        path.push(part);
        let Ok(meta) = path.symlink_metadata() else {
            return false;
        };
        if !meta.is_dir() || is_hidden_or_link(&meta) {
            return false;
        }
    }
    true
}

pub fn is_hidden_or_link(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // junction 会把扫描引到项目外；Windows 隐藏项也不一定有点号前缀。
        const HIDDEN_OR_REPARSE: u32 = 0x2 | 0x400;
        if meta.file_attributes() & HIDDEN_OR_REPARSE != 0 {
            return true;
        }
    }
    false
}

// 允许没有元数据的普通资产使用项目相对路径。已有 .meta 损坏、重复或被替换时
// 不能退回路径，否则移动后会悄悄指向另一个文件。
pub fn identity(root: &Path, path: &str, catalog: &AssetCatalog) -> Result<String, String> {
    match root.join(format!("{path}.meta")).symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(path.into()),
        Err(e) => return Err(e.to_string()),
        Ok(meta) if !meta.is_file() || is_hidden_or_link(&meta) => {
            return Err(format!("Check {path}.meta for a readable GUID."))
        }
        Ok(_) => {}
    }
    let file = root.join(path);
    let guid = catalog
        .guid_for_path(&file)
        .ok_or_else(|| format!("{path}.meta has no valid GUID"))?;
    let reference = format!("guid://{guid}");
    catalog.resolve_unique(&reference)?;
    Ok(reference)
}
