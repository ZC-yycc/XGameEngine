//! 只在显式导航时读取一层目录。回填前不改动表单，不创建试探文件。
use super::*;

pub(in crate::app) struct Browser {
    location: String,
    folder: PathBuf,
    children: Vec<PathBuf>,
    error: bool,
}

pub(in crate::app) enum Pick {
    Stay,
    Cancel,
    Select(PathBuf),
}

impl Browser {
    pub(in crate::app) fn new(path: &Path) -> Self {
        let start = path
            .ancestors()
            .find(|p| p.is_absolute() && p.is_dir())
            .map(Path::to_owned)
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        let mut browser = Self {
            location: String::new(),
            folder: PathBuf::new(),
            children: Vec::new(),
            error: false,
        };
        browser.read(start);
        browser
    }

    fn read(&mut self, path: PathBuf) {
        self.location = display_path(&path);
        self.error = true;
        if !path.is_absolute() {
            return;
        }
        let Ok(entries) = std::fs::read_dir(&path) else {
            return;
        };
        let mut children: Vec<_> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.to_str().is_some() && p.is_dir())
            .collect();
        children.sort_unstable();
        self.children = children;
        self.folder = path;
        self.error = false;
    }

    pub(in crate::app) fn show(&mut self, ui: &mut Ui, opening: bool) -> Pick {
        let mut next = None;
        let mut pick = Pick::Stay;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.folder.parent().is_some(), egui::Button::new("Up"))
                .clicked()
            {
                next = self.folder.parent().map(Path::to_owned);
            }
            let enter = ui
                .allocate_ui(egui::vec2(ui.available_width() - 60., 26.), |ui| {
                    line_input(ui, &mut self.location, r"D:\Games", false)
                })
                .inner;
            if ui.button("Go").clicked() || enter {
                next = Some(PathBuf::from(&self.location));
            }
        });
        let valid = !self.error && self.location == display_path(&self.folder);
        if !valid {
            ui.colored_label(
                GOLD,
                if self.error {
                    "Cannot read this folder. Check the absolute path and permissions."
                } else {
                    "Choose Go to load the folder."
                },
            );
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(valid, egui::Button::new("Use Folder"))
                .clicked()
            {
                pick = Pick::Select(self.folder.clone());
            }
            if !opening
                && ui
                    .add_enabled(valid, egui::Button::new("New Project Here"))
                    .on_hover_text("Use this parent and enter a project name")
                    .clicked()
            {
                pick = Pick::Select(self.folder.join(""));
            }
            if ui.button("Back to Form").clicked() {
                pick = Pick::Cancel;
            }
        });
        if valid {
            if self.children.is_empty() {
                ui.colored_label(MUTED, "No subfolders");
            }
            egui::ScrollArea::vertical()
                .id_salt(&self.folder)
                .max_height(150.)
                .show_rows(ui, 24., self.children.len(), |ui, rows| {
                    for i in rows {
                        let child = &self.children[i];
                        ui.horizontal(|ui| {
                            icon(ui, Icon::Folder, GOLD);
                            let label = child.file_name().unwrap_or_default().to_string_lossy();
                            if ui
                                .add(
                                    egui::Label::new(label.as_ref())
                                        .truncate()
                                        .sense(egui::Sense::click()),
                                )
                                .on_hover_text(display_path(child))
                                .clicked()
                            {
                                next = Some(child.clone());
                            }
                        });
                    }
                });
        }
        if let Some(path) = next {
            self.read(path);
        }
        pick
    }
}
