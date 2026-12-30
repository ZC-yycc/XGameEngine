//! 另存只在 Review Copy 读取目录。停靠和折叠仅保留当前项目的路径与审核结果。
use super::project_manager::directory::{Browser, Pick};
use super::{
    project::{display_path, Location},
    scene_prompt::line_input,
    theme::*,
    windows::Tab,
    EditorApp,
};
use crate::EditorState;
use eframe::egui::{self, Ui};
use std::path::Path;
use xgc_store::project::{CopyKind, CopyReview};

const CHANGED: &str =
    "Copy failed. Check the source, destination and disk space, then review again.";

#[derive(Default)]
pub(super) struct CopyPanel {
    path: String,
    checked: Option<Checked>,
    error: Option<&'static str>,
    focus: bool,
    filter: Filter,
    browse: Option<Browser>,
}
#[derive(Default, PartialEq, Clone, Copy)]
enum Filter {
    #[default]
    All,
    Included,
    Skipped,
}
struct Checked {
    plan: CopyReview,
    free: Option<u64>,
    scene: String,
    revision: u64,
    dirty: bool,
    accept_draft: bool,
}

impl EditorApp<'_> {
    pub(super) fn request_project_copy(&mut self) {
        if self.state.current_scene().is_some() && self.can_leave_project() {
            self.open_tab(Tab::Copy);
        }
    }

    // 先由工作页接住 Esc，不能再传给 Scene 取消对象选择。保留目标路径，重新打开须再审核。
    pub(super) fn leave_copy(&mut self) {
        if let Some(panel) = &mut self.windows.copy {
            if panel.browse.take().is_some() {
                return;
            }
            panel.checked = None;
        }
        self.windows.close(Tab::Copy);
    }

    pub(super) fn project_copy(&mut self, ui: &mut Ui) {
        let mut panel = self.windows.copy.take().unwrap_or_else(|| {
            Box::new(CopyPanel {
                focus: true,
                ..Default::default()
            })
        });
        let editable = !self.state.is_playing() && !self.windows.exporting();
        let (save, cancel) = panel.show(ui, &self.state, editable);
        if cancel {
            self.windows.close(Tab::Copy);
            return;
        }
        if save && editable && self.can_leave_project() {
            if let Some(checked) = panel.checked.take() {
                if checked
                    .plan
                    .destination()
                    .parent()
                    .and_then(free_space)
                    .is_none_or(|available| available >= checked.plan.bytes())
                    && self.state.accept_project_copy(&checked.plan).is_ok()
                {
                    self.status = Some(format!(
                        "Switched to project copy  {}",
                        display_path(checked.plan.destination())
                    ));
                    self.project_changed(ui.ctx(), None);
                    return;
                }
                panel.error = Some(CHANGED);
            }
        }
        self.windows.copy = Some(panel);
    }
}

impl CopyPanel {
    fn review(&mut self, state: &EditorState) {
        self.checked = None;
        self.error = None;
        let path = Path::new(self.path.trim());
        if !path.is_absolute()
            || path.try_exists().unwrap_or(true)
            || !path.parent().is_some_and(Path::is_dir)
        {
            self.error =
                Some("Enter a new folder in an existing directory. Existing files are protected.");
            return;
        }
        match state.review_project_copy(path) {
            Ok(plan) => {
                self.checked = Some(Checked {
                    free: plan.destination().parent().and_then(free_space),
                    plan,
                    scene: state.current_scene().unwrap_or_default().into(),
                    revision: state.world().revision(),
                    dirty: state.is_dirty(),
                    accept_draft: false,
                });
                self.filter = Filter::All;
            }
            Err(_) => {
                self.error =
                    Some("Check source files. Choose a folder outside projects and releases.");
            }
        }
    }

    fn show(&mut self, ui: &mut Ui, state: &EditorState, editable: bool) -> (bool, bool) {
        if let Some(browser) = &mut self.browse {
            ui.strong("Choose a parent folder");
            let leaf = state
                .project_root()
                .and_then(Path::file_name)
                .and_then(|s| s.to_str())
                .unwrap_or("Project");
            let suggested = format!("{leaf}-Copy");
            ui.colored_label(MUTED, format!("New folder name    {suggested}"))
                .on_hover_text("You can edit the name before copying.");
            match browser.show(ui, true) {
                Pick::Stay => {}
                Pick::Cancel => self.browse = None,
                Pick::Select(folder) => {
                    self.path = display_path(&folder.join(suggested));
                    self.checked = None;
                    self.error = None;
                    self.browse = None;
                    self.focus = true;
                }
            }
            return (false, false);
        }
        let mut save = false;
        let mut cancel = false;
        if editable
            && self.checked.as_ref().is_some_and(|c| {
                Some(c.scene.as_str()) != state.current_scene()
                    || c.revision != state.world().revision()
                    || c.dirty != state.is_dirty()
            })
        {
            self.checked = None;
            self.error = Some("Scene changed. Review the copy again.");
        }
        ui.horizontal(|ui| {
            let allowed = editable
                && self.checked.as_ref().is_some_and(|checked| {
                    checked.enough_space()
                        && (!checked.plan.scene_conflict() || checked.accept_draft)
                });
            save = ui
                .add_enabled_ui(allowed, |ui| {
                    tool(ui, Icon::Save, "Save and Switch", INK, true)
                })
                .inner
                .on_disabled_hover_text("Stop Play and review the destination first")
                .clicked();
            cancel = ui
                .button("Cancel")
                .on_hover_text("Clear the form and close")
                .clicked();
            if !editable {
                ui.colored_label(GOLD, "Stop Play or wait for export");
            }
        });
        if let Some(c) = self.checked.as_mut().filter(|c| c.plan.scene_conflict()) {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    GOLD,
                    "Scene changed on disk. The original will stay untouched.",
                );
                ui.add_enabled_ui(editable, |ui| {
                    ui.checkbox(&mut c.accept_draft, "Use my draft in the copy")
                });
            });
        }
        ui.separator();
        egui::ScrollArea::vertical().id_salt("copy-form").auto_shrink([false,false]).show(ui,|ui|{
            ui.spacing_mut().item_spacing.y=4.;
            let wide=ui.available_width()>=810.;
            if wide{
                ui.columns(2,|cols|{
                    Self::source(&mut cols[0],state);
                    self.destination(&mut cols[1],state,editable);
                });
            }else{
                Self::source(ui,state);
                ui.separator();
                self.destination(ui,state,editable);
            }
            if let Some(error)=self.error{ui.colored_label(AXES[0],error);}
            ui.separator();
            if let Some(checked)=&self.checked{
                checked.details(ui,&mut self.filter);
            }else{
                ui.colored_label(MUTED,"Review files and free space. The original stays open until the copy is verified.");
            }
        });
        (save, cancel)
    }

    fn source(ui: &mut Ui, state: &EditorState) {
        let Some(project) = &state.project else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            icon(ui, Icon::Folder, GOLD);
            ui.strong("Current project");
            ui.colored_label(MUTED, Location::kind(project.manifest_path()));
            ui.label(&project.manifest().name);
        });
        let root = display_path(project.manifest_path().parent().unwrap_or(project.root()));
        ui.add(egui::Label::new(&root).truncate())
            .on_hover_text(&root);
        ui.horizontal_wrapped(|ui| {
            if state.is_dirty() {
                ui.colored_label(GOLD, "Draft");
            } else {
                ui.colored_label(MUTED, "Saved");
            }
            ui.label(state.current_scene().unwrap_or_default());
            ui.colored_label(MUTED, "Game ID");
            ui.label(project.manifest().game_id.as_str());
        });
        if state.is_dirty() {
            ui.colored_label(GOLD, "Unsaved scene changes go to the copy only.");
        }
    }

    fn destination(&mut self, ui: &mut Ui, state: &EditorState, editable: bool) {
        ui.horizontal(|ui| {
            icon(ui, Icon::Folder, BLUE);
            ui.strong("Destination");
            ui.colored_label(MUTED, "New folder");
            if tool(ui, Icon::Folder, "Browse", INK, false).clicked() {
                let start = Path::new(self.path.trim())
                    .parent()
                    .filter(|p| p.is_absolute())
                    .or_else(|| state.project_root().and_then(Path::parent))
                    .unwrap_or(Path::new(""));
                self.browse = Some(Browser::new(start));
            }
        });
        let before = self.path.clone();
        let enter = line_input(
            ui,
            &mut self.path,
            r"D:\Games\MyCopy",
            std::mem::take(&mut self.focus),
        );
        if before != self.path {
            self.checked = None;
            self.error = None;
        }
        ui.horizontal_wrapped(|ui| {
            let review = ui
                .add_enabled_ui(editable, |ui| {
                    tool(ui, Icon::Refresh, "Review Copy", INK, false)
                })
                .inner
                .clicked();
            if editable && (review || enter) {
                self.review(state);
            }
            if let Some(c) = &self.checked {
                ui.colored_label(GREEN, "New game ID");
                ui.label(c.plan.game_id().as_str());
            }
        });
        ui.colored_label(
            MUTED,
            "Separate saves and undo history. Existing saves stay with the original.",
        );
    }
}
impl Checked {
    fn enough_space(&self) -> bool {
        self.free.is_none_or(|free| free >= self.plan.bytes())
    }
    fn details(&self, ui: &mut Ui, filter: &mut Filter) {
        let destination = display_path(self.plan.destination());
        ui.horizontal(|ui| {
            ui.colored_label(MUTED, "Final folder");
            ui.add(egui::Label::new(&destination).truncate())
                .on_hover_text(&destination);
        });
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(MUTED, "Copy size");
            ui.label(size(self.plan.bytes()))
                .on_hover_text("File contents only. Disk allocation can be larger.");
            ui.separator();
            ui.colored_label(MUTED, "Free space");
            ui.label(self.free.map(size).unwrap_or_else(|| "Unavailable".into()));
            ui.separator();
            let copied = self
                .plan
                .entries()
                .filter(|(_, kind, _)| !matches!(kind, CopyKind::Skip | CopyKind::Folder))
                .count();
            let skipped = self
                .plan
                .entries()
                .filter(|(_, kind, _)| *kind == CopyKind::Skip)
                .count();
            ui.selectable_value(filter, Filter::All, "All");
            ui.selectable_value(filter, Filter::Included, format!("Copy  {copied}"));
            ui.selectable_value(filter, Filter::Skipped, format!("Skip  {skipped}"));
        });
        if !self.enough_space() {
            ui.colored_label(
                AXES[0],
                "Not enough free space. Choose another destination or free space and review again.",
            );
        }
        let rows: Vec<_> = self
            .plan
            .entries()
            .filter(|(_, kind, _)| match filter {
                Filter::All => true,
                Filter::Included => *kind != CopyKind::Skip,
                Filter::Skipped => *kind == CopyKind::Skip,
            })
            .collect();
        let row_height = ui.text_style_height(&egui::TextStyle::Body).max(21.);
        egui::ScrollArea::vertical()
            .id_salt(("copy-files", *filter as u8))
            .max_height(ui.available_height().max(85.))
            .auto_shrink([false, false])
            .show_rows(ui, row_height, rows.len(), |ui, range| {
                for &(path, kind, bytes) in &rows[range] {
                    let (label, color) = match kind {
                        CopyKind::File => ("Copy", INK),
                        CopyKind::Draft => ("Draft", GOLD),
                        CopyKind::Manifest => ("New ID", GREEN),
                        CopyKind::Folder => ("Folder", MUTED),
                        CopyKind::Skip => ("Skip", MUTED),
                    };
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [56., row_height],
                            egui::Label::new(egui::RichText::new(label).color(color)),
                        );
                        let name = path.to_string_lossy().replace('\\', "/");
                        ui.allocate_ui(egui::vec2(ui.available_width() - 116., row_height), |ui| {
                            ui.add(egui::Label::new(&name).truncate())
                                .on_hover_text(&name);
                        });
                        if !matches!(kind, CopyKind::Skip | CopyKind::Folder) {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.colored_label(MUTED, size(bytes));
                                },
                            );
                        }
                    });
                }
            });
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KiB", bytes as f64 / 1024.),
        1_048_576..1_073_741_824 => format!("{:.1} MiB", bytes as f64 / 1_048_576.),
        _ => format!("{:.2} GiB", bytes as f64 / 1_073_741_824.),
    }
}

#[cfg(windows)]
fn free_space(parent: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            path: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let path: Vec<_> = parent.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0;
    // 安全性说明。 父目录已经由存储层规范化。以零结尾的路径和可写计数器在同步调用内有效，
    // 只取当前用户可用的字节，两个不关心的卷总量参数按 Win32 约定传空。
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(available)
}

#[cfg(unix)]
fn free_space(parent: &Path) -> Option<u64> {
    // POSIX 的 -P 固定列顺序。只在审核时查询，失败就标为未知，不臆测可用空间。
    let output = std::process::Command::new("/bin/df")
        .env("LC_ALL", "C")
        .arg("-Pk")
        .arg(parent)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let line = std::str::from_utf8(&output.stdout).ok()?.lines().nth(1)?;
    line.split_whitespace()
        .nth(3)?
        .parse::<u64>()
        .ok()?
        .checked_mul(1024)
}
#[cfg(not(any(windows, unix)))]
fn free_space(_: &Path) -> Option<u64> {
    None
}
