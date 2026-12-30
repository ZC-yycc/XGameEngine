//! 捕获只存计时与来源，不保存游戏世界、脚本正文或设备句柄。读取后绝不访问报告里的资源引用。
use super::{device::Device, EditorState, History, LIMIT};
use crate::app::project::display_path;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use xgc_asset::content_digest;

#[cfg(test)]
mod tests;

pub(super) type Result<T> = std::result::Result<T, &'static str>;
const MAX_BYTES: usize = 16 * 1024 * 1024;
const PREFIX: &[u8] = b"xgc-profile-1\n";
const BAD: &str = "Invalid capture data. Check the file and try again.";
const ACCESS: &str = "Cannot read this capture. Choose a local file.";
const SAVE: &str = "Cannot save here. Check the editor data directory.";
const INTEGRITY: &str = "Capture integrity check failed.";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Source {
    project: Option<String>,
    manifest: Option<String>,
    scene: String,
    dirty: bool,
    generation: Option<u64>,
}

impl Source {
    pub(super) fn record(state: &EditorState) -> Self {
        let scene = state
            .play
            .as_ref()
            .and_then(|session| session.runner.current_scene().map(|name| name.to_string()))
            .or_else(|| state.current_scene().map(str::to_owned))
            .or_else(|| Some(state.path()?.file_name()?.to_str()?.to_owned()))
            .unwrap_or_else(|| "Untitled".into());
        let manifest = state
            .project
            .as_ref()
            .and_then(|project| serde_json::to_vec(project.manifest()).ok())
            .map(|bytes| content_digest(&bytes));
        Self {
            scene,
            project: state.project_name().map(str::to_owned),
            manifest,
            dirty: state.is_dirty(),
            generation: state.play_scene_generation(),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Origin {
    source: Source,
    adapter: String,
    timestamps: bool,
    editor: String,
    saved: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Recording<T> {
    origin: Origin,
    data: T,
}

fn encode(origin: Origin, data: &History) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(&Recording { origin, data }).map_err(|_| BAD)?;
    if bytes.len() + PREFIX.len() + 65 > MAX_BYTES {
        return Err("Capture too large. Record fewer frames.");
    }
    Ok([PREFIX, content_digest(&bytes).as_bytes(), b"\n", &bytes].concat())
}

impl Recording<History> {
    fn read(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Err(ACCESS);
        }
        let mut buf = Vec::new();
        File::open(path)
            .and_then(|f| f.take(MAX_BYTES as u64 + 1).read_to_end(&mut buf))
            .map_err(|_| ACCESS)?;
        if buf.len() > MAX_BYTES {
            return Err("File exceeds the 16 MiB capture limit.");
        }
        Self::decode(&buf)
    }

    fn decode(buf: &[u8]) -> Result<Self> {
        let body = buf
            .strip_prefix(PREFIX)
            .ok_or("Unsupported capture format.")?;
        let (header, bytes) = body.split_at_checked(65).ok_or(INTEGRITY)?;
        if header[64] != b'\n' || &header[..64] != content_digest(bytes).as_bytes() {
            return Err(INTEGRITY);
        }
        let capture: Self = serde_json::from_slice(bytes).map_err(|_| BAD)?;
        if !capture.valid() {
            return Err(BAD);
        }
        Ok(capture)
    }

    fn valid(&self) -> bool {
        let data = &self.data;
        let source = &self.origin.source;
        let hash = |hex: &str| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit());
        if !(1..=LIMIT).contains(&data.frames.len())
            || !hash(&self.origin.editor)
            || self.origin.saved == 0
            || self.origin.adapter.is_empty()
            || source.scene.is_empty()
            || source.scene.len() > 4096
            || source.project.as_ref().is_some_and(|s| s.len() > 1024)
            || self.origin.adapter.len() > 1024
            || source.manifest.is_some() != source.project.is_some()
            || source.manifest.as_deref().is_some_and(|h| !hash(h))
        {
            return false;
        }
        let (first, last) = data.chart.bounds(data.frames.len());
        if last >= data.frames.len() || data.selected.is_none_or(|i| i < first || i > last) {
            return false;
        }
        let mut previous = 0;
        let mut step = 0;
        for f in &data.frames {
            if f.id <= previous
                || f.step.is_some() != source.generation.is_some()
                || f.step.is_some_and(|i| i < step)
                || (f.paused && (f.step.is_none() || f.interval.is_some()))
                || f.interval.is_some_and(|v| v.is_zero())
                || (f.game.is_none() && f.scene.is_none())
                || [f.game, f.scene]
                    .iter()
                    .flatten()
                    .any(|c| c.size.contains(&0))
            {
                return false;
            }
            previous = f.id;
            step = f.step.unwrap_or(0);
            if let Some(fixed) = &f.fixed {
                if fixed.count == 0
                    || Some(fixed.generation) != source.generation
                    || fixed.slowest.as_ref().is_some_and(|h| {
                        h.entity.is_some() != h.slot.is_some()
                            || h.path.is_empty()
                            || h.path.len() > 4096
                    })
                {
                    return false;
                }
            }
            if let Some(Ok(g)) = &f.gpu {
                if !self.origin.timestamps
                    || !(1..=256).contains(&g.passes.len())
                    || g.span.is_zero()
                    || g.passes.iter().map(|p| p.end).max() != Some(g.span)
                    || g.passes
                        .iter()
                        .any(|p| p.label.is_empty() || p.label.len() > 512 || p.start > p.end)
                {
                    return false;
                }
            }
            if let Some(a) = &f.assets {
                for row in [&a.read, &a.decode, &a.upload] {
                    if row.model.len() > 4096
                        || row.peak > row.total
                        || (row.count == 0 && !row.total.is_zero())
                    {
                        return false;
                    }
                }
            }
        }
        true
    }
}

fn destination(base: &Path, project: Option<&Path>) -> Result<PathBuf> {
    if !base.is_absolute() {
        return Err(SAVE);
    }
    let root = project
        .map(|p| p.canonicalize().map_err(|_| SAVE))
        .transpose()?;
    let outside = |p: &Path| {
        if root.as_ref().is_some_and(|project| p.starts_with(project))
            || p.ancestors()
                .any(|ancestor| ancestor.join("project.xgc").is_file())
        {
            return Err("Use an editor data directory outside game projects.");
        }
        Ok(())
    };
    // 建目录前沿最近的已存在祖先解析链接，避免在工程内创建空目录。
    let existing = base.ancestors().find(|p| p.exists()).ok_or(SAVE)?;
    outside(&existing.canonicalize().map_err(|_| SAVE)?)?;
    fs::create_dir_all(base).map_err(|_| SAVE)?;
    let dir = base.canonicalize().map_err(|_| SAVE)?;
    outside(&dir)?;
    Ok(dir)
}

fn save(
    folder: &Path,
    project: Option<&Path>,
    data: &History,
    source: &Source,
    device: &Device,
) -> Result<PathBuf> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| SAVE)?;
    let exe = std::env::current_exe()
        .and_then(fs::read)
        .map_err(|_| "Cannot identify this editor build.")?;
    let origin = Origin {
        source: source.clone(),
        adapter: device.adapter.clone().ok_or("No capture device.")?,
        timestamps: device.supported,
        editor: content_digest(&exe),
        saved: now.as_secs(),
    };
    let bytes = encode(origin, data)?;
    // 连本版读者都无法接受的采样不能显示保存成功。
    Recording::decode(&bytes)?;
    let dir = destination(folder, project)?;
    let scene = Path::new(&source.scene)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Scene");
    let slug = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .take(18)
            .collect::<String>()
    };
    let label = slug(source.project.as_deref().unwrap_or("Standalone"));
    let frame = data.current().ok_or(BAD)?.id;
    let path = dir.join(format!(
        "{}-{label}-{}-frame{frame}.xgcprofile",
        now.as_nanos(),
        slug(scene)
    ));
    let mut file = File::create_new(&path).map_err(|_| SAVE)?;
    if file
        .write_all(&bytes)
        .and_then(|_| file.sync_all())
        .is_err()
    {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(SAVE);
    }
    Ok(path)
}

#[derive(Default, PartialEq)]
enum Page {
    #[default]
    Live,
    Files,
    Review,
}

#[derive(Default)]
pub(super) struct Library {
    page: Page,
    from_review: bool,
    directory: Option<PathBuf>,
    files: Vec<PathBuf>,
    path: String,
    filter: String,
    error: Option<&'static str>,
    saved: bool,
    opened: Option<Recording<History>>,
}

impl Library {
    pub(super) fn active(&self) -> bool {
        self.page != Page::Live
    }
    pub(super) fn leave(&mut self) {
        self.page = Page::Live;
    }

    fn refresh(&mut self) {
        self.files.clear();
        let Some(dir) = self.directory.as_deref() else {
            return;
        };
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => {
                self.error = Some("Cannot list the capture directory.");
                return;
            }
        };
        self.files = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "xgcprofile"))
            .collect();
        self.files.sort_unstable_by(|a, b| b.cmp(a));
    }

    pub(super) fn browse(&mut self) {
        self.from_review = self.page == Page::Review;
        self.page = Page::Files;
        if self.directory.is_none() {
            self.directory = crate::app::personal::directory().map(|p| p.join("Profiler"));
        }
        self.saved = false;
        self.error = None;
        self.refresh();
    }

    fn open(&mut self) {
        self.saved = false;
        match Recording::read(Path::new(self.path.trim().trim_matches('"'))) {
            Ok(value) => {
                self.opened = Some(value);
                self.error = None;
                self.page = Page::Review;
            }
            Err(err) => self.error = Some(err),
        }
    }

    fn back(&mut self) {
        self.page = if self.from_review {
            Page::Review
        } else {
            Page::Live
        };
    }
}

use super::{egui, Ui, BLUE, GOLD, MUTED};

impl Library {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        state: &EditorState,
        data: &History,
        source: Option<&Source>,
        device: &Device,
    ) {
        if self.page == Page::Review {
            self.review(ui);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong("Captures");
            if ui.button("Back to Profiler").clicked() {
                self.back();
            }
            if ui.button("Refresh").clicked() {
                self.error = None;
                self.refresh();
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("capture-files")
            .show(ui, |ui| {
                ui.set_width((ui.available_width() - 10.).max(1.));
                ui.horizontal_wrapped(|ui| {
                    let enabled =
                        self.directory.is_some() && source.is_some() && !data.frames.is_empty();
                    if ui
                        .add_enabled(enabled, egui::Button::new("Save Capture"))
                        .on_hover_text(
                            "Save all live frames, including the current selection and zoom.",
                        )
                        .on_disabled_hover_text(
                            "Record at least one frame and check the editor data directory.",
                        )
                        .clicked()
                    {
                        match save(
                            self.directory.as_deref().unwrap(),
                            state.project_root(),
                            data,
                            source.unwrap(),
                            device,
                        ) {
                            Ok(path) => {
                                self.error = None;
                                self.saved = true;
                                self.path = display_path(&path);
                                self.filter.clear();
                                self.refresh();
                            }
                            Err(err) => {
                                self.saved = false;
                                self.error = Some(err);
                            }
                        }
                    }
                    ui.label(format!("Live buffer   {} frames", data.frames.len()));
                    if self.saved {
                        ui.colored_label(BLUE, "Capture saved");
                    }
                });
                if let Some(path) = &self.directory {
                    let path = path.display().to_string();
                    ui.add(egui::Label::new(&path).truncate())
                        .on_hover_text(&path);
                } else {
                    ui.colored_label(GOLD, "Editor data directory unavailable.");
                }
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    let room = (ui.available_width() - 118.).max(140.);
                    let path = ui.add(
                        egui::TextEdit::singleline(&mut self.path)
                            .desired_width(room)
                            .hint_text("Path to .xgcprofile"),
                    );
                    if path.changed() {
                        self.saved = false;
                        self.error = None;
                    }
                    if ui.button("Open Capture").clicked() {
                        self.open();
                    }
                });
                if let Some(err) = self.error {
                    ui.colored_label(GOLD, err);
                    if self.from_review {
                        ui.label("The previous capture is still available.");
                    }
                }
                ui.separator();
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter).hint_text("Search local captures"),
                );
                let query = self.filter.trim().to_lowercase();
                let mut next = None;
                let mut shown = 0;
                for path in &self.files {
                    let Some(file) = path.file_name().and_then(|name| name.to_str()) else {
                        continue;
                    };
                    if !file.to_lowercase().contains(&query) {
                        continue;
                    }
                    if shown >= 100 {
                        ui.colored_label(
                            MUTED,
                            "Showing the first 100 matches. Refine your search.",
                        );
                        break;
                    }
                    shown += 1;
                    if ui
                        .selectable_label(self.path == display_path(path), file)
                        .on_hover_text("Open this capture")
                        .clicked()
                    {
                        next = Some(display_path(path));
                    }
                }
                if shown == 0 {
                    ui.colored_label(
                        MUTED,
                        if query.is_empty() {
                            "No local captures."
                        } else {
                            "No matching capture."
                        },
                    );
                }
                if let Some(path) = next {
                    self.path = path;
                    self.open();
                }
            });
    }

    fn review(&mut self, ui: &mut Ui) {
        let mut files = false;
        let mut live = false;
        let record = self.opened.as_mut().unwrap();
        let origin = &record.origin;
        let src = &origin.source;
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(BLUE, "Saved capture");
            live = ui
                .button("Back to Live")
                .on_hover_text("Return to the paused live buffer.")
                .clicked();
            files = ui.button("Captures").clicked();
            ui.separator();
            ui.selectable_value(&mut record.data.scene, false, "Game camera");
            ui.selectable_value(&mut record.data.scene, true, "Scene camera");
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(src.project.as_deref().unwrap_or("Standalone scene"));
            ui.label(&src.scene);
            if src.dirty {
                ui.colored_label(GOLD, "Unsaved at start");
            }
            ui.colored_label(MUTED, format!("Build {}", &origin.editor[..12]))
                .on_hover_text(format!("Editor binary\n{}", origin.editor));
            if let Some(h) = &src.manifest {
                ui.colored_label(MUTED, format!("Manifest {}", &h[..12]))
                    .on_hover_text(h);
            }
            ui.colored_label(MUTED, &origin.adapter);
        });
        ui.separator();
        record.data.inspect(ui, true, None, origin.timestamps);
        if live {
            self.leave();
        } else if files {
            self.browse();
        }
    }
}

#[cfg(test)]
impl super::Stats {
    pub(in crate::app) fn test_capture_directory(&mut self, dir: &Path) {
        self.archive.directory = Some(dir.to_owned());
    }
    pub(in crate::app) fn archive_snapshot(
        &self,
    ) -> Option<(Vec<u64>, u64, usize, std::time::Duration)> {
        let data = &self.archive.opened.as_ref()?.data;
        let f = data.current()?;
        let gpu = f.gpu.as_ref()?.as_ref().ok()?;
        Some((data.visible_ids(), f.id, gpu.passes.len(), gpu.span))
    }
}
