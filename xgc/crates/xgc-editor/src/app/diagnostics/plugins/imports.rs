//! 直接从校验过的句柄读取普通 PE 导入表。没有执行入口，也不解析或探测依赖的装载位置。
use object::read::pe::{ImageNtHeaders, PeFile};
use std::collections::BTreeSet;
use xgc_store::VerifiedNativePlugin;

pub(in crate::app) fn imports(file: &mut VerifiedNativePlugin) -> String {
    // 诊断不能为一个很大的二进制分配任意多内存。文件校验与预览上限独立。
    let Ok(metadata) = file.library_file().metadata() else {
        return "Direct imports unavailable".into();
    };
    if metadata.len() > 64 * 1024 * 1024 {
        return "Direct imports unavailable (over 64 MiB)".into();
    }
    let names = file.read_library().ok().and_then(|bytes| read(&bytes));
    match names {
        Some(names) if names.is_empty() => "No direct imports".into(),
        Some(names) => names.into_iter().collect::<Vec<_>>().join(", "),
        None => "Direct imports unavailable".into(),
    }
}

fn read(bytes: &[u8]) -> Option<BTreeSet<String>> {
    match object::FileKind::parse(bytes).ok()? {
        object::FileKind::Pe32 => names::<object::pe::ImageNtHeaders32>(bytes),
        object::FileKind::Pe64 => names::<object::pe::ImageNtHeaders64>(bytes),
        _ => None,
    }
}

fn names<Pe: ImageNtHeaders>(bytes: &[u8]) -> Option<BTreeSet<String>> {
    let pe = PeFile::<Pe>::parse(bytes).ok()?;
    let mut result = BTreeSet::new();
    let Some(table) = pe.import_table().ok()? else {
        return Some(result);
    };
    let mut descriptors = table.descriptors().ok()?;
    for _ in 0..512 {
        let Some(entry) = descriptors.next().ok()? else {
            return Some(result);
        };
        let name =
            std::str::from_utf8(table.name(entry.name.get(object::LittleEndian)).ok()?).ok()?;
        if name.is_empty() || name.len() > 260 || name.chars().any(char::is_control) {
            return None;
        }
        result.insert(name.to_owned());
    }
    None
}
