//! 从同一个 Windows 句柄取最终路径和文件 ID，避免拿另一次路径查询的结果给该文件背书。

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io;
use std::mem::size_of;
use std::os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle};
use std::path::{Path, PathBuf};

use windows_sys::Win32::Storage::FileSystem::{
    FileIdInfo, GetFileInformationByHandleEx, GetFinalPathNameByHandleW, FILE_ID_INFO,
    FILE_SHARE_READ,
};

/// 打开期间只与其他读取者共享，防止普通写入或删除改变校验的字节。
pub fn open_read_shared(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

/// 文件 ID 只在卷内唯一。使用完整 ID，以便识别指向同一文件的硬链接。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileIdentity(u64, [u8; 16]);

#[allow(unsafe_code)]
pub fn opened_file_location(file: &File) -> io::Result<(PathBuf, FileIdentity)> {
    let handle = file.as_raw_handle();
    let mut buffer = vec![0; 512];
    let path = loop {
        // SAFETY: 句柄由 file 借用，缓冲区足够写入传入的 UTF-16 长度。
        let len = unsafe {
            GetFinalPathNameByHandleW(handle, buffer.as_mut_ptr(), buffer.len() as u32, 0)
        } as usize;
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        if len < buffer.len() {
            break PathBuf::from(OsString::from_wide(&buffer[..len]));
        }
        buffer.resize(len + 1, 0);
    };
    let mut info = FILE_ID_INFO::default();
    // SAFETY: FileIdInfo 要求的出参是 FILE_ID_INFO，出参大小与句柄均有效。
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileIdInfo,
            (&mut info as *mut FILE_ID_INFO).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((
        path,
        FileIdentity(info.VolumeSerialNumber, info.FileId.Identifier),
    ))
}
