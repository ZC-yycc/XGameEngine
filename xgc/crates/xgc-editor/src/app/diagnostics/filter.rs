//! 计数基于关键词和来源过滤后的真实记录。折叠与严重度筛选都不改变这个分母。
use super::{egui, EditorState, Issue, Kind, Ui};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Source {
    #[default]
    All,
    Scripts,
    Assets,
    Plugins,
    Runtime,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Self::All => "All sources",
            Self::Scripts => "Scripts",
            Self::Assets => "Assets",
            Self::Plugins => "Plugins",
            Self::Runtime => "Runtime",
        }
    }

    fn of(issue: &Issue) -> Self {
        match issue.kind {
            Kind::Script(_) => Self::Scripts,
            Kind::Missing(_) => Self::Assets,
            Kind::Plugin => Self::Plugins,
            Kind::Startup | Kind::Runtime => Self::Runtime,
        }
    }
}

#[derive(Default)]
pub(super) struct Filter {
    pub query: String,
    source: Source,
    errors: Option<bool>,
}

pub(super) struct Row<'a> {
    pub issue: &'a Issue,
    pub location: String,
    pub path: String,
    pub count: usize,
}

impl Row<'_> {
    pub fn record(&self) -> String {
        let issue = self.issue;
        let mut text = format!(
            "{}   {}   {}\n{}\n{}",
            Source::of(issue).name(),
            issue.kind.label(),
            self.location,
            self.path,
            issue.message
        );
        if !issue.reference.is_empty() && issue.source.is_some() {
            text.push_str(&format!("\n{}", issue.reference));
        }
        if let Some(event) = &issue.script {
            text.push_str(&format!("\n{}", event.versions()));
        }
        text
    }
}

impl Filter {
    pub fn show(&mut self, ui: &mut Ui, counts: [usize; 2]) -> bool {
        let was = (self.source, self.errors);
        egui::ComboBox::from_id_salt("log-source")
            .selected_text(self.source.name())
            .width(103.)
            .show_ui(ui, |ui| {
                for src in [
                    Source::All,
                    Source::Scripts,
                    Source::Assets,
                    Source::Plugins,
                    Source::Runtime,
                ] {
                    ui.selectable_value(&mut self.source, src, src.name());
                }
            });
        for (error, label) in [(true, "Errors"), (false, "Info")] {
            let active = self.errors == Some(error);
            if ui
                .selectable_label(active, format!("{label} ({})", counts[error as usize]))
                .on_hover_text("Count before collapsing. Click the selected level to show both.")
                .clicked()
            {
                self.errors = (!active).then_some(error);
            }
        }
        was != (self.source, self.errors)
    }

    pub fn rows<'a>(&self, state: &'a EditorState, fold: bool) -> (Vec<Row<'a>>, [usize; 2]) {
        let query = self.query.trim().to_lowercase();
        let mut counts = [0; 2];
        let mut folded = std::collections::HashMap::<&Issue, usize>::new();
        let mut rows = Vec::<Row<'a>>::new();
        for (step, issue) in state.play_log.entries.iter().rev() {
            if self.source != Source::All && self.source != Source::of(issue) {
                continue;
            }
            let mut location = format!("{}   Step {step}", issue.scene);
            if let Some(id) = issue.entity {
                location.push_str(&format!("   #{id}"));
            }
            let mut path = issue.source.as_ref().unwrap_or(&issue.reference).clone();
            if let Some(n) = issue.line {
                path.push_str(&format!("   Line {n}"));
            }
            let plugin_path = issue.kind == Kind::Plugin
                && state.project.as_ref().is_some_and(|p| {
                    p.manifest()
                        .native_plugins
                        .iter()
                        .flat_map(|d| d.paths())
                        .any(|path| path.to_lowercase().contains(&query))
                });
            if !query.is_empty()
                && !plugin_path
                && !issue
                    .script
                    .as_ref()
                    .is_some_and(|script| script.versions().to_lowercase().contains(&query))
                && ![
                    issue.kind.label(),
                    &issue.reference,
                    &issue.message,
                    &location,
                    &path,
                ]
                .iter()
                .any(|s| s.to_lowercase().contains(&query))
            {
                continue;
            }

            let error = issue.kind.error();
            counts[error as usize] += 1;
            if self.errors.is_some_and(|level| level != error) {
                continue;
            }
            if fold {
                if let Some(&i) = folded.get(issue) {
                    rows[i].count += 1;
                    continue;
                }
                folded.insert(issue, rows.len());
            }
            rows.push(Row {
                issue,
                location,
                path,
                count: 1,
            });
        }
        (rows, counts)
    }
}
