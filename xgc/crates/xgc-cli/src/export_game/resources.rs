//! 使用系统资源接口给本次新复制的游戏模板写入版本、图标和启动配置。
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::System::LibraryLoader::{
    BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW,
};
use xgc_asset::game::GameLaunch;

pub(super) fn version([major, minor, patch]: [u16; 3]) -> Vec<u8> {
    // VS_VERSION_INFO 的数值部分按 DWORD 对齐，文件版本和产品版本保持相同。
    let mut words = vec![0u16, 52, 0];
    words.extend("VS_VERSION_INFO\0".encode_utf16());
    words.push(0);
    let high = (u32::from(major) << 16) | u32::from(minor);
    let low = u32::from(patch) << 16;
    for v in [
        0xfeef04bd, 0x10000, high, low, high, low, 0x3f, 0, 0x40004, 1, 0, 0, 0,
    ] {
        words.push(v as u16);
        words.push((v >> 16) as u16);
    }
    words[0] = (words.len() * 2) as u16;
    words.into_iter().flat_map(u16::to_le_bytes).collect()
}

pub(super) fn write(
    exe: &Path,
    app: &GameLaunch,
    version: &[u8],
    icon: Option<&[u8]>,
) -> Result<(), String> {
    let file: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let data = serde_json::to_vec(app).map_err(|e| e.to_string())?;
    let mut group = vec![0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 32, 0];
    let mut resources = vec![(10usize, data.as_slice()), (16, version)];
    if let Some(png) = icon {
        // 单张 256 像素 PNG。GRPICONDIRENTRY 末尾是图标资源编号，宽高 0 表示 256。
        group.extend((png.len() as u32).to_le_bytes());
        group.extend(1u16.to_le_bytes());
        resources.push((3, png));
        resources.push((14, &group));
    }
    let error = || format!("写入游戏资源失败：{}", std::io::Error::last_os_error());
    // SAFETY: exe 只指向新建暂存目录内的模板副本，路径有终止符。所有切片保持到提交完毕。
    // MAKEINTRESOURCEW 使用低 16 位整数，任何失败都只丢弃此次会话。
    unsafe {
        let handle = BeginUpdateResourceW(file.as_ptr(), 0);
        if handle.is_null() {
            return Err(error());
        }
        for (kind, bytes) in resources {
            if UpdateResourceW(
                handle,
                std::ptr::without_provenance(kind),
                std::ptr::without_provenance(1),
                0,
                bytes.as_ptr().cast(),
                bytes.len() as u32,
            ) == 0
            {
                let e = error();
                EndUpdateResourceW(handle, 1);
                return Err(e);
            }
        }
        if EndUpdateResourceW(handle, 0) == 0 {
            return Err(error());
        }
    }
    Ok(())
}
