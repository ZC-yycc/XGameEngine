//! 系统字体只在前面的字面缺字时才打开。每个候选组最多持有一个字面，
//! 由进程共享的 Faces 拥有字节，字形缓存和 GPU 资源不会延长其生命周期。
use ab_glyph::FontRef;
use std::sync::OnceLock;

pub(super) struct Family {
    candidates: &'static [&'static str],
    bytes: OnceLock<Storage>,
    face: OnceLock<Option<FontRef<'static>>>,
}

impl Family {
    pub(super) fn new(candidates: &'static [&'static str]) -> Self {
        Self {
            candidates,
            bytes: OnceLock::new(),
            face: OnceLock::new(),
        }
    }

    pub(super) fn get(&'static self) -> Option<&'static FontRef<'static>> {
        self.face
            .get_or_init(|| {
                for path in self.candidates {
                    let Some(storage) = Storage::open(path) else {
                        continue;
                    };
                    // 先验证集合第 0 面，失败的候选立即释放。只在首次命中时解析两次，
                    // 让字面安全借用固定位置的存储，不构造自引用或泄漏候选文件。
                    if FontRef::try_from_slice(storage.bytes()).is_ok() {
                        let data = self.bytes.get_or_init(|| storage);
                        return FontRef::try_from_slice(data.bytes()).ok();
                    }
                }
                None
            })
            .as_ref()
    }
}

enum Storage {
    #[cfg(windows)]
    Mapped(mapped::FontFile),
    Owned(Vec<u8>),
}

impl Storage {
    fn open(path: &str) -> Option<Self> {
        #[cfg(windows)]
        if let Some(file) = mapped::FontFile::open(path) {
            return Some(Self::Mapped(file));
        }
        // 文件系统不支持映射、文件共享模式冲突或其他平台时仍使用同一字面。
        std::fs::read(path).ok().map(Self::Owned)
    }

    fn bytes(&self) -> &[u8] {
        match self {
            #[cfg(windows)]
            Self::Mapped(file) => file.bytes(),
            Self::Owned(data) => data,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::Faces;

    #[test]
    fn text_only_opens_required_faces_and_reuses_the_same_bytes() {
        const FONT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fonts/XGCUIFallback.otf");
        static TEST: OnceLock<Faces> = OnceLock::new();
        let faces = TEST.get_or_init(|| {
            Faces::assemble(
                vec![Family::new(&[file!(), FONT]), Family::new(&[FONT])],
                vec![Family::new(&[FONT])],
            )
            .unwrap()
        });
        let regular = faces.find('A', false).unwrap();
        assert!(std::ptr::eq(regular, faces.primary()));
        assert!(faces.regular[1].face.get().is_none());
        assert!(faces.bold[0].face.get().is_none());
        assert!(!std::ptr::eq(regular, faces.find('A', true).unwrap()));
        assert!(faces.regular[1].face.get().is_none());
        #[cfg(windows)]
        assert!(matches!(
            faces.regular[0].bytes.get(),
            Some(Storage::Mapped(_))
        ));
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod mapped {
    use std::{fs::File, os::windows::io::AsRawHandle, ptr};
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Memory::{
            CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_READ,
            MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READONLY,
        },
    };

    pub(super) struct FontFile {
        // 与视图一起持有只共享读的句柄。调用范围仅限引擎内固定的系统字体路径。
        _file: File,
        view: MEMORY_MAPPED_VIEW_ADDRESS,
        len: usize,
    }

    // SAFETY: 只读文件视图属于进程，允许跨线程读取。没有可写引用，唯一的
    // Unmap 在最后一个借用结束、独占析构时执行，不依赖创建它的线程。
    unsafe impl Send for FontFile {}
    unsafe impl Sync for FontFile {}

    impl FontFile {
        pub(super) fn open(path: &str) -> Option<Self> {
            let file = xgc_base::open_read_shared(std::path::Path::new(path)).ok()?;
            let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
            if len == 0 || len > isize::MAX as usize {
                return None;
            }
            // SAFETY: 同一只读句柄取长度并按文件大小创建匿名映射。视图持有独立引用，
            // 映射对象的创建句柄不论建视图成败都在此关闭。
            let view = unsafe {
                let mapping = CreateFileMappingW(
                    file.as_raw_handle(),
                    ptr::null(),
                    PAGE_READONLY,
                    0,
                    0,
                    ptr::null(),
                );
                if mapping.is_null() {
                    return None;
                }
                let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, len);
                CloseHandle(mapping);
                view
            };
            if view.Value.is_null() {
                return None;
            }
            Some(Self {
                _file: file,
                view,
                len,
            })
        }

        pub(super) fn bytes(&self) -> &[u8] {
            // SAFETY: 视图非空、长度等于已映射的字节数，借用受 self 和文件句柄约束。
            unsafe { std::slice::from_raw_parts(self.view.Value.cast(), self.len) }
        }
    }

    impl Drop for FontFile {
        fn drop(&mut self) {
            // SAFETY: 只释放本对象唯一拥有的有效视图一次，之后自动关闭文件。
            unsafe {
                UnmapViewOfFile(self.view);
            }
        }
    }
}
