//! 只读已校验句柄。普通导入、PE 机器类型与导出符号能定位常见装载问题，但不证明 ABI 或依赖可信。
use crate::app::theme::{BLUE, GOLD, MUTED};
use eframe::egui::{self, Ui};
use object::read::pe::{ImageNtHeaders, PeFile};
use std::{collections::BTreeSet, fmt::Write, path::Path};
use xgc_base::plugin_abi::{ABI_VERSION, DESCRIPTOR_SYMBOL};
use xgc_store::VerifiedNativePlugin;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Location {
    Missing,
    Invalid,
    Unknown,
    System,
    Contract,
}
impl Location {
    fn label(self) -> &'static str {
        match self {
            Self::Missing => "Not in System32",
            Self::Invalid => "Not a file name",
            Self::Unknown => "Not checked",
            Self::System => "In System32",
            Self::Contract => "Windows API set",
        }
    }
    fn check(dir: Option<&Path>, name: &str) -> Self {
        // 导入表来自未授权的库。绝对路径、目录或设备名不得触发任何文件查询。
        if name.contains(['/', '\\'])
            || xgc_base::path::normalize_project_relative(name).as_deref() != Ok(name)
        {
            return Self::Invalid;
        }
        let lower = name.to_ascii_lowercase();
        if (lower.starts_with("api-ms-") || lower.starts_with("ext-ms-")) && lower.ends_with(".dll")
        {
            return Self::Contract;
        }
        let Some(dir) = dir else { return Self::Unknown };
        match dir.join(name).symlink_metadata() {
            Ok(m) if m.is_file() => Self::System,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::Missing,
            _ => Self::Unknown,
        }
    }
}

pub(in crate::app) struct Inspection {
    image: Result<Image, &'static str>,
}
struct Image {
    machine: &'static str,
    dll: bool,
    entry: bool,
    imports: Vec<(Location, String)>,
    folder: Option<std::path::PathBuf>,
}
impl Image {
    fn entry_label(&self) -> &'static str {
        if self.entry {
            "Descriptor export found"
        } else {
            "Missing descriptor export"
        }
    }
    fn host_label(&self) -> String {
        format!(
            "Windows {}   ·   XGC ABI v{}   ·   Image {} {}",
            std::env::consts::ARCH,
            ABI_VERSION,
            self.machine,
            if self.dll { "DLL" } else { "(not a DLL)" }
        )
    }
    fn header_ok(&self) -> bool {
        self.machine == std::env::consts::ARCH && self.dll
    }
}
const UNAVAILABLE: &str = "Direct imports unavailable";
const LIMITS: &str = concat!(
    "Static check only. API sets, delayed imports, indirect dependencies ",
    "and runtime loading need separate review."
);
impl Inspection {
    pub(in crate::app) fn read(file: &mut VerifiedNativePlugin) -> Self {
        let image = match file.library_file().metadata() {
            Err(_) => Err("Cannot read the verified library."),
            Ok(m) if m.len() > 64 * 1024 * 1024 => {
                Err("Library exceeds the 64 MiB inspection limit.")
            }
            Ok(_) => file
                .read_library()
                .ok()
                .and_then(|bytes| parse(&bytes))
                .ok_or("Invalid or unsupported PE image."),
        };
        Self { image }
    }

    #[cfg(windows)]
    pub(in crate::app) fn names(&self) -> String {
        match &self.image {
            Err(_) => UNAVAILABLE.into(),
            Ok(image) if image.imports.is_empty() => "No direct imports".into(),
            Ok(image) => image
                .imports
                .iter()
                .map(|(_, name)| name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        }
    }

    pub(in crate::app) fn summary(&self) -> String {
        let mut result = String::new();
        match &self.image {
            Err(message) => {
                let _ = writeln!(result, "{UNAVAILABLE}   {message}");
            }
            Ok(image) => {
                let _ = writeln!(result, "{}\n{}", image.host_label(), image.entry_label());
                if let Some(path) = &image.folder {
                    let _ = writeln!(result, "System32   {}", path.display());
                }
                for (status, name) in &image.imports {
                    let _ = writeln!(result, "{}   {name}", status.label());
                }
            }
        }
        result.push_str(LIMITS);
        result
    }

    pub(in crate::app) fn show(&self, ui: &mut Ui) {
        let image = match &self.image {
            Err(message) => {
                ui.colored_label(GOLD, *message);
                return;
            }
            Ok(image) => image,
        };
        ui.colored_label(
            if image.header_ok() { MUTED } else { GOLD },
            image.host_label(),
        );
        ui.colored_label(if image.entry { BLUE } else { GOLD }, image.entry_label());
        if let Some(dir) = &image.folder {
            ui.label(dir.display().to_string());
        }
        if image.imports.is_empty() {
            ui.label("No direct imports");
        }
        for (status, name) in &image.imports {
            ui.horizontal_wrapped(|ui| {
                let color = if *status < Location::System {
                    GOLD
                } else {
                    MUTED
                };
                ui.add_sized(
                    [135., 18.],
                    egui::Label::new(egui::RichText::new(status.label()).color(color)),
                );
                ui.add(egui::Label::new(name).selectable(true).wrap());
            });
        }
        ui.colored_label(MUTED, LIMITS);
    }
}

fn parse(bytes: &[u8]) -> Option<Image> {
    match object::FileKind::parse(bytes).ok()? {
        object::FileKind::Pe32 => inspect::<object::pe::ImageNtHeaders32>(bytes),
        object::FileKind::Pe64 => inspect::<object::pe::ImageNtHeaders64>(bytes),
        _ => None,
    }
}
fn inspect<Pe: ImageNtHeaders>(bytes: &[u8]) -> Option<Image> {
    let pe = PeFile::<Pe>::parse(bytes).ok()?;
    let file = pe.nt_headers().file_header();
    let machine = match file.machine.get(object::LittleEndian) {
        object::pe::IMAGE_FILE_MACHINE_AMD64 => "x86_64",
        object::pe::IMAGE_FILE_MACHINE_I386 => "x86",
        object::pe::IMAGE_FILE_MACHINE_ARM64 => "aarch64",
        _ => "unknown",
    };
    let dll = file.characteristics.get(object::LittleEndian) & object::pe::IMAGE_FILE_DLL != 0;
    let symbol = DESCRIPTOR_SYMBOL.strip_suffix(&[0])?;
    let mut entry = false;
    if let Some(exports) = pe.export_table().ok()? {
        if exports.name_pointers().len() > 65536 {
            return None;
        }
        for (pointer, index) in exports.name_iter() {
            if exports.name_from_pointer(pointer).ok()? == symbol {
                entry = exports.address_by_index(index.into()).ok()? != 0;
                break;
            }
        }
    }
    let mut names = BTreeSet::new();
    if let Some(table) = pe.import_table().ok()? {
        let mut descriptors = table.descriptors().ok()?;
        let mut count = 0;
        while let Some(item) = descriptors.next().ok()? {
            count += 1;
            if count > 512 {
                return None;
            }
            let name =
                std::str::from_utf8(table.name(item.name.get(object::LittleEndian)).ok()?).ok()?;
            if name.is_empty() || name.len() > 260 || name.chars().any(char::is_control) {
                return None;
            }
            names.insert(name.to_owned());
        }
    }
    #[cfg(windows)]
    let folder = xgc_host::native::plugin_system_directory().ok();
    #[cfg(not(windows))]
    let folder = None;
    let mut imports = names
        .into_iter()
        .map(|name| (Location::check(folder.as_deref(), &name), name))
        .collect::<Vec<_>>();
    imports.sort();
    Some(Image {
        machine,
        dll,
        entry,
        imports,
        folder,
    })
}
