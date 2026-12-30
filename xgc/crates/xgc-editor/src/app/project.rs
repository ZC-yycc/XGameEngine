//! 标题、项目栏和另存确认使用打开时已核验的清单位置。每帧绘制不扫描磁盘。
use super::{navigation::Orbit, theme::*, EditorApp, EditorState};
use eframe::egui::{self, RichText};
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}

// 同名副本可能只在中间某层目录不同。折叠共用的子目录，把分叉位置留在工程名旁。
// 只生成显示文本，不把省略过的路径用于打开、写入或授权。
fn distinct_suffix<'a>(
    root: &Path,
    recent: impl IntoIterator<Item = &'a PathBuf>,
) -> Option<String> {
    let common = recent
        .into_iter()
        .filter(|other| other.as_path() != root)
        .map(|other| {
            root.components()
                .rev()
                .zip(other.components().rev())
                .take_while(|(a, b)| a == b)
                .count()
        })
        .max()?;
    if common < 2 {
        return None;
    }
    let branch = root.ancestors().nth(common)?;
    Some(display_path(&branch.join("…").join(root.file_name()?)))
}

/// 单行位置优先保留完整的末级目录。直接绘制量过的字形，避免标签二次截断。
pub(super) fn path_label<'a>(
    ui: &mut egui::Ui,
    path: &str,
    recent: impl IntoIterator<Item = &'a PathBuf>,
    name: Option<&str>,
    color: egui::Color32,
) -> egui::Response {
    ui.label(path_galley(
        ui,
        path,
        recent,
        name,
        color,
        ui.available_width(),
    ))
}

pub(super) fn path_galley<'a>(
    ui: &egui::Ui,
    path: &str,
    recent: impl IntoIterator<Item = &'a PathBuf>,
    name: Option<&str>,
    color: egui::Color32,
    room: f32,
) -> std::sync::Arc<egui::Galley> {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let layout = |text| ui.painter().layout_no_wrap(text, font.clone(), color);
    let folder = Path::new(path);
    let prefix = name
        .filter(|&n| folder.file_name().is_none_or(|leaf| leaf != n))
        .map_or_else(String::new, |n| format!("{n}    "));
    let full = layout(format!("{prefix}{path}"));
    if full.size().x <= room {
        return full;
    }

    // 同名目录常位于不同盘或不同父目录。尽量从分隔符处省略，避免留下半截目录名。
    let hint = distinct_suffix(folder, recent);
    if let Some(text) = &hint {
        let compact = layout(format!("{prefix}{text}"));
        if compact.size().x <= room {
            return compact;
        }
    }
    let path = hint.as_deref().unwrap_or(path);
    let mut parts = path.rmatch_indices(std::path::is_separator);
    let leaf = parts.next().map_or(0, |(i, _)| i);
    let root = path
        .find(std::path::is_separator)
        .map_or("", |i| &path[..=i]);
    let named = (!prefix.is_empty()).then(|| format!("{prefix}{root}…"));
    for head in named
        .into_iter()
        .chain([format!("{root}…"), "…".to_owned()])
    {
        let mut shown = layout(format!("{head}{}", &path[leaf..]));
        if shown.size().x > room {
            continue;
        }
        for (start, _) in parts {
            if start < root.len() {
                break;
            }
            let next = layout(format!("{head}{}", &path[start..]));
            if next.size().x > room {
                break;
            }
            shown = next;
        }
        return shown;
    }
    // 文件夹本身过长时，保留常用于区分副本的末尾版本号。
    let leaf = &path[leaf..];
    let starts: Vec<_> = leaf.char_indices().map(|(i, _)| i).collect();
    let too_wide = starts.partition_point(|&i| layout(format!("…{}", &leaf[i..])).size().x > room);
    let start = starts.get(too_wide).copied().unwrap_or(leaf.len());
    layout(format!("…{}", &leaf[start..]))
}

pub(super) struct Location {
    pub(super) kind: &'static str,
    pub(super) path: String,
}

impl Location {
    pub(super) fn read(state: &EditorState) -> Option<Self> {
        let project = state.project.as_ref()?;
        let root = project.manifest_path().parent()?;
        Some(Self {
            kind: Self::kind(project.manifest_path()),
            path: display_path(root),
        })
    }

    pub(super) fn kind(manifest: &Path) -> &'static str {
        let root = manifest.parent().unwrap_or(manifest);
        if xgc_store::project::containing_release(manifest).is_some() {
            "Build copy"
        } else if root.join("project.xgc.in").is_file() && root.join("files.txt").is_file() {
            "Source project"
        } else {
            "Standalone"
        }
    }

    pub(super) fn reveal(&self) -> Result<(), String> {
        #[cfg(target_os = "windows")]
        let program = "explorer.exe";
        #[cfg(target_os = "macos")]
        let program = "open";
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let program = "xdg-open";
        if !Path::new(&self.path).is_dir() {
            return Err("Project folder moved. Reopen the project.".into());
        }
        let mut child = Command::new(program)
            .arg(&self.path)
            .spawn()
            .map_err(|err| format!("Cannot open the project folder. {err}"))?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

impl EditorApp<'_> {
    pub(super) fn window_title(&self) -> String {
        match (&self.location, self.state.project_name()) {
            (Some(loc), Some(name)) => {
                format!("XGC Editor  |  {}   {name}  |  {}", loc.kind, loc.path)
            }
            _ => "XGC Editor".into(),
        }
    }

    pub(super) fn project_bar(&mut self, ui: &mut egui::Ui) {
        let Some(loc) = &self.location else {
            ui.label(RichText::new("Standalone").color(MUTED));
            icon(ui, Icon::Folder, GOLD);
            return;
        };
        ui.spacing_mut().item_spacing.x = 5.;
        let editable = !self.state.is_playing() && self.state.current_scene().is_some();
        let copy = ui
            .add_enabled_ui(editable, |ui| tool(ui, Icon::Save, "Save As", BLUE, false))
            .inner
            .on_hover_text("Save a separate project including unsaved scene changes")
            .on_disabled_hover_text("Stop Play and open a registered project scene first");
        if tool(ui, Icon::Folder, "Open Folder", GOLD, false)
            .on_hover_text(&loc.path)
            .clicked()
        {
            if let Err(err) = loc.reveal() {
                self.status = Some(err);
            }
        }
        #[cfg(windows)]
        let export = ui
            .add_enabled_ui(editable, |ui| {
                tool(ui, Icon::Cube, "Export Game", GREEN, false)
            })
            .inner
            .on_hover_text("Package the saved project as a Windows game")
            .on_disabled_hover_text("Stop Play and open a registered scene first");
        ui.separator();
        let release = loc.kind == "Build copy";
        ui.colored_label(if release { GOLD } else { GREEN }, loc.kind)
            .on_hover_text(if release {
                "Rebuilding can replace this folder. Save a separate copy first."
            } else {
                &loc.path
            });
        let path = path_label(
            ui,
            &loc.path,
            self.recent.roots(),
            self.state.project_name(),
            MUTED,
        )
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::Copy)
        .on_hover_text(format!("Copy project path\n{}", loc.path));
        if path.clicked() {
            ui.ctx().copy_text(loc.path.clone());
            self.status = Some("Project path copied".into());
        }
        if copy.clicked() {
            self.request_project_copy();
        }
        #[cfg(windows)]
        if export.clicked() {
            self.request_export();
        }
    }

    pub(super) fn reset_scene_panels(&mut self) {
        self.windows.changes = Default::default();
        self.windows.close(super::windows::Tab::PrefabReview);
        self.close_precise();
        self.windows.close(super::windows::Tab::Resources);
        self.placement = None;
        self.occlusion = Default::default();
        self.stats = Default::default();
        self.dependencies = Default::default();
        self.pending_pick = None;
        self.leave_source();
        self.object_query.clear();
        self.field_query.clear();
        self.field_details = None;
        self.plugin_details = None;
        self.reveal_component = None;
        self.tree = Default::default();
        self.source_audition = Default::default();
        self.camera_preview.reset();
        self.game.invalidate();
        self.show_collision = false;
        self.gizmos = Default::default();
        self.particle_preview = None;
        self.hud = None;
        self.last_selection = None;
        self.original_color = None;
        self.reveal_field = None;
        self.marquee = None;
        self.gizmo = None;
        self.orbit = Orbit::from_world(self.state.world());
    }

    pub(super) fn remember_project(&mut self, replaced: Option<&Path>) {
        if let Some(root) = self
            .state
            .project
            .as_ref()
            .and_then(|p| p.manifest_path().parent())
        {
            if let Err(err) = self
                .recent
                .remember(Path::new(&display_path(root)), replaced)
            {
                self.status = Some(format!(
                    "Project open. Could not save recent projects. {err}"
                ));
            }
        }
    }

    pub(super) fn project_changed(&mut self, ctx: &egui::Context, replaced: Option<&Path>) {
        self.scene_views = Default::default();
        self.windows.reset_project();
        self.importer = Default::default();
        self.source_visit = None;
        self.diagnostics = Default::default();
        self.location = Location::read(&self.state);
        self.reset_scene_panels();
        self.asset_query.clear();
        self.browser = Default::default();
        self.assets = None;
        self.resources = None;
        self.material_snapshot = None;
        self.selected_asset = None;
        self.precise = Default::default();
        self.reset_asset_renderer();
        self.remember_project(replaced);
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(self.window_title()));
    }

    pub(super) fn reset_asset_renderer(&mut self) {
        self.release_material_renderer();
        if let Some(picker) = &mut self.windows.picker {
            picker.lit = None;
        }
        self.camera_preview.invalidate();
        self.game.invalidate();
        // 纹理与 GPU 连接可复用，但模型缓存和资源解析器绑定工程根，窗口尺寸不变也要替换。
        if let Some(mut v) = self.viewport.take() {
            v.renderer = self.project_renderer(&v.context);
            self.viewport = Some(v);
        }
    }
}
