//! 标题、项目栏和另存确认使用打开时已核验的清单位置。每帧绘制不扫描磁盘。
use super::{navigation::Orbit, theme::*, EditorApp, EditorState};
use eframe::egui::{self, RichText};
use std::path::Path;
use std::process::Command;

pub(super) fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}

pub(super) struct Location {
    kind: &'static str,
    path: String,
}

impl Location {
    pub(super) fn read(state: &EditorState) -> Option<Self> {
        let project = state.project.as_ref()?;
        let root = project.manifest_path().parent()?;
        let kind = if project.is_release_copy() {
            "发布副本"
        } else if root.join("project.xgc.in").is_file() && root.join("files.txt").is_file() {
            "源码工程"
        } else {
            "独立工程"
        };
        Some(Self {
            kind,
            path: display_path(root),
        })
    }

    fn label(&self, ui: &egui::Ui, name: &str) -> String {
        // 同名工程经常共享很长的父目录，空间不足时优先保留末端的文件夹名。
        let font = egui::TextStyle::Body.resolve(ui.style());
        let prefix = format!("{name}  ·  ");
        let room = ui.available_width() - 8.;
        ui.fonts(|fonts| {
            let width = |text: &str| {
                text.chars()
                    .map(|c| fonts.glyph_width(&font, c))
                    .sum::<f32>()
            };
            let mut rest = room - width(&prefix);
            if width(&self.path) <= rest {
                return prefix + &self.path;
            }
            rest -= width("…");
            let start = self
                .path
                .char_indices()
                .rev()
                .take_while(|(_, c)| {
                    rest -= fonts.glyph_width(&font, *c);
                    rest >= 0.
                })
                .last()
                .map_or(self.path.len(), |(i, _)| i);
            format!("{prefix}…{}", &self.path[start..])
        })
    }

    pub(super) fn reveal(&self) -> Result<(), String> {
        #[cfg(target_os = "windows")]
        let program = "explorer.exe";
        #[cfg(target_os = "macos")]
        let program = "open";
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let program = "xdg-open";
        if !Path::new(&self.path).is_dir() {
            return Err("工程目录已移动，请重新打开工程".into());
        }
        let mut child = Command::new(program)
            .arg(&self.path)
            .spawn()
            .map_err(|err| format!("无法打开工程目录：{err}"))?;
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
                format!("XGC Editor  |  {} · {name}  |  {}", loc.kind, loc.path)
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
            .add_enabled_ui(editable, |ui| tool(ui, Icon::Save, "另存工程", BLUE, false))
            .inner
            .on_hover_text("另存为独立工程，包含当前场景的未保存修改")
            .on_disabled_hover_text("请先停止 Play 并打开工程中的登记场景");
        if tool(ui, Icon::Folder, "打开目录", GOLD, false)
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
                tool(ui, Icon::Cube, "导出游戏", GREEN, false)
            })
            .inner
            .on_hover_text("打包已保存的工程，生成独立 Windows 游戏")
            .on_disabled_hover_text("请先停止 Play 并打开登记场景");
        ui.separator();
        let release = loc.kind == "发布副本";
        ui.colored_label(if release { GOLD } else { GREEN }, loc.kind)
            .on_hover_text(if release {
                "重新构建可能替换此目录，请及时另存工程"
            } else {
                &loc.path
            });
        let label = loc.label(ui, self.state.project_name().unwrap_or_default());
        ui.add(egui::Label::new(RichText::new(label).color(MUTED)).truncate())
            .on_hover_text(self.window_title());
        if copy.clicked() {
            self.request_project_copy();
        }
        #[cfg(windows)]
        if export.clicked() {
            self.request_export();
        }
    }

    pub(super) fn reset_scene_panels(&mut self) {
        self.object_query.clear();
        self.field_query.clear();
        self.tree = Default::default();
        self.last_selection = None;
        self.original_color = None;
        self.reveal_field = None;
        self.gizmo = None;
        self.orbit = Orbit::from_world(self.state.world());
    }

    pub(super) fn switch_to_copy(&mut self, ctx: &egui::Context, path: &str) -> Result<(), String> {
        self.state.save_project_as(Path::new(path.trim()))?;
        self.status = Some(format!("已切换到独立工程  {path}"));
        self.project_changed(ctx, None);
        Ok(())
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
                self.status = Some(format!("工程已打开，最近工程列表未保存：{err}"));
            }
        }
    }

    pub(super) fn project_changed(&mut self, ctx: &egui::Context, replaced: Option<&Path>) {
        self.diagnostics = Default::default();
        self.location = Location::read(&self.state);
        self.reset_scene_panels();
        self.asset_query.clear();
        self.asset_kind = None;
        self.assets = None;
        self.resources = None;
        self.selected_asset = None;
        self.prefab_open = false;
        self.prefab_path.clear();
        self.prefab_position = [0.; 3];
        self.reset_asset_renderer();
        self.remember_project(replaced);
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(self.window_title()));
    }

    pub(super) fn reset_asset_renderer(&mut self) {
        // 纹理与 GPU 连接可复用，但模型缓存和资源解析器绑定工程根，窗口尺寸不变也要替换。
        if let Some(mut v) = self.viewport.take() {
            v.renderer = self.project_renderer(&v.context);
            self.viewport = Some(v);
        }
    }
}
