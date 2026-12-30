//! 回放审阅只操作明确选择的记录。切换布局或关闭标签保留现场，失败不替换上次结果。
mod data;
mod run;

use super::{egui, Ui, BLUE, GOLD, GREEN, MUTED};
use crate::EditorState;
use data::{Result, Run};
use run::Job;
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct Panel {
    path: String,
    reference: String,
    review: Option<Box<Review>>,
    job: Option<Job>,
    bundle: Option<PathBuf>,
    notice: Option<Result<String>>,
    stale: bool,
}

struct Review {
    run: Run,
    reference: Option<Run>,
    difference: Option<(u64, &'static str)>,
    image_change: Option<u64>,
    end: u64,
    selected: u64,
}

impl Review {
    fn read(path: &str, reference: &str) -> Result<Self> {
        let run = Run::open(path)?;
        let reference = (!reference.trim().is_empty())
            .then(|| Run::open(reference))
            .transpose()?;
        let difference = reference.as_ref().and_then(|other| run.mismatch(other));
        let image_change = reference.as_ref().and_then(|other| run.image_change(other));
        let fault = run.report.first.as_ref().map(|e| e.step);
        let selected = fault
            .into_iter()
            .chain(difference.map(|(step, _)| step))
            .chain(image_change)
            .min()
            .unwrap_or(run.report.frames);
        let end = selected.clamp(1, run.report.frames);
        Ok(Self {
            run,
            reference,
            difference,
            image_change,
            end,
            selected,
        })
    }

    fn details(&mut self, ui: &mut Ui) {
        let report = &self.run.report;
        ui.horizontal_wrapped(|ui| {
            if let Some(issue) = &report.first {
                if ui.button(format!("First issue   {}", issue.step)).clicked() {
                    self.selected = issue.step;
                }
                ui.colored_label(GOLD, format!("{:?}", issue.code));
                if let Some(id) = issue.entity {
                    ui.label(format!("Object #{id}"));
                }
                if let Some(slot) = issue.slot {
                    ui.label(format!("Script slot {slot}"));
                }
                if let Some(line) = issue.line {
                    ui.label(format!("Line {line}"));
                }
            } else {
                ui.colored_label(GREEN, "No runtime errors reported");
            }
            ui.colored_label(
                MUTED,
                format!("{} / {} steps recorded", report.completed, report.frames),
            );
        });
        if let Some(reference) = &self.reference {
            ui.horizontal_wrapped(|ui| {
                if let Some((step, kind)) = self.difference {
                    if ui.button(format!("First difference   {step}")).clicked() {
                        self.selected = step;
                    }
                    ui.colored_label(GOLD, kind);
                } else {
                    ui.colored_label(
                        if report.success && reference.report.success {
                            GREEN
                        } else {
                            GOLD
                        },
                        "Simulation steps match",
                    );
                }
                if let Some(step) = self.image_change {
                    if ui.button(format!("First image change   {step}")).clicked() {
                        self.selected = step;
                    }
                }
                if report.input != reference.report.input {
                    ui.colored_label(GOLD, "Different inputs");
                }
                if report.player != reference.report.player {
                    ui.colored_label(GOLD, "Different players");
                }
                if report.initial != reference.report.initial {
                    ui.colored_label(GOLD, "Different initial worlds");
                }
                if report.scene != reference.report.scene {
                    ui.colored_label(GOLD, "Different starting scenes");
                }
                if report.first != reference.report.first {
                    ui.colored_label(GOLD, "Different diagnostics");
                }
            });
        }
        let last = report
            .frames
            .max(self.reference.as_ref().map_or(0, |r| r.report.frames));
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.selected > 1, egui::Button::new("Previous"))
                .clicked()
            {
                self.selected -= 1;
            }
            ui.label("Step");
            ui.add(egui::DragValue::new(&mut self.selected).range(0..=last));
            if ui
                .add_enabled(self.selected < last, egui::Button::new("Next"))
                .clicked()
            {
                self.selected += 1;
            }
            ui.colored_label(MUTED, format!("Reproduce through step {}", self.end));
            if let Some(other) = &self.reference {
                if report.device.is_some() || other.report.device.is_some() {
                    if report.device != other.report.device {
                        ui.colored_label(
                            GOLD,
                            "Device records differ. Check the original frames separately.",
                        );
                    } else if let (Some(a), Some(b)) = (
                        report.captures.iter().find(|c| c.step == self.selected),
                        other
                            .report
                            .captures
                            .iter()
                            .find(|c| c.step == self.selected),
                    ) {
                        if a.png == b.png {
                            ui.colored_label(GREEN, "PNG files match");
                        } else {
                            ui.colored_label(GOLD, "PNG files differ");
                        }
                    } else {
                        ui.colored_label(MUTED, "No paired images at this step");
                    }
                }
            }
        });
        ui.separator();
        if let Some(other) = &self.reference {
            if ui.available_width() > 950. {
                ui.columns(2, |columns| {
                    evidence(&mut columns[0], "Run", &self.run, self.selected);
                    evidence(&mut columns[1], "Reference", other, self.selected);
                });
            } else {
                evidence(ui, "Run", &self.run, self.selected);
                ui.separator();
                evidence(ui, "Reference", other, self.selected);
            }
        } else {
            evidence(ui, "Run", &self.run, self.selected);
        }
    }
}

fn evidence(ui: &mut Ui, label: &str, run: &Run, n: u64) {
    let report = &run.report;
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(BLUE, label)
            .on_hover_text(run.folder.display().to_string());
        ui.label(match report.source {
            Some(xgc_host::window::report::Source::Project) => "Project",
            Some(xgc_host::window::report::Source::Package) => "Package",
            None => "Source unavailable",
        });
        ui.label(match report.mode {
            xgc_host::window::report::Mode::Window => "Window",
            xgc_host::window::report::Mode::Offscreen => "Offscreen",
            xgc_host::window::report::Mode::Cpu => "CPU",
        });
        let tag = |ui: &mut Ui, name: &str, digest: &str| {
            let len = if ui.max_rect().width() < 490. { 6 } else { 8 };
            let tag = egui::RichText::new(format!("{name}  {}", &digest[..len])).color(MUTED);
            ui.add(egui::Label::new(tag).extend()).on_hover_text(digest);
        };
        if let Some(manifest) = &report.manifest {
            tag(ui, "Manifest", manifest);
        }
        tag(ui, "Player", &report.player);
        if let Some(device) = &report.device {
            tag(ui, "GPU", device);
        }
    });
    if let Some(row) = run.step(n) {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Step {n}"));
            if let Some(frame) = report.captures.iter().find(|c| c.step == n) {
                ui.colored_label(MUTED, format!("PNG  {}", &frame.png[..8]))
                    .on_hover_text(&frame.png);
            }
            ui.colored_label(BLUE, format!("Pose  {}", &row.pose[..10]))
                .on_hover_text(&row.pose);
            ui.label(format!(
                "{} objects   Generation {}",
                row.entities, row.generation
            ));
            ui.add(egui::Label::new(&row.scene).truncate())
                .on_hover_text(&row.scene);
        });
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!("World {:016x}", row.world));
            ui.monospace(format!("PCM {:016x}", row.pcm));
            ui.colored_label(MUTED, format!("{} of {} nonzero", row.nonzero, row.samples));
        });
    } else if n == 0 {
        ui.label(report.initial.map_or_else(
            || "No initial world".into(),
            |value| format!("Initial world {value:016x}"),
        ));
    } else {
        ui.colored_label(GOLD, "No completed step here");
    }
}

fn folder_field(ui: &mut Ui, label: &str, value: &mut String, hint: &str) -> bool {
    ui.horizontal(|ui| {
        ui.add_sized([108., 22.], egui::Label::new(label));
        let id = ui.make_persistent_id(label);
        let focused = ui.memory(|m| m.has_focus(id));
        let mut layout = |ui: &Ui, text: &str, room: f32| {
            crate::app::project::path_galley(ui, text, [], None, ui.visuals().text_color(), room)
        };
        let edit = egui::TextEdit::singleline(value)
            .id(id)
            .desired_width(f32::INFINITY)
            .hint_text(hint);
        let response = if focused {
            ui.add(edit)
        } else {
            ui.add(edit.layouter(&mut layout))
        };
        if response.gained_focus() {
            // 缩写只用于失焦时的显示。进入编辑即选中完整目录，便于粘贴替换。
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
                use egui::text::{CCursor, CCursorRange};
                state.cursor.set_char_range(Some(CCursorRange::two(
                    CCursor::new(0),
                    CCursor::new(value.chars().count()),
                )));
                state.store(ui.ctx(), id);
            }
        }
        response.on_hover_text(value.as_str()).changed()
    })
    .inner
}

impl Panel {
    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        if let (Some(job), Some(review)) = (&mut self.job, &self.review) {
            match job.check(review) {
                Ok(None) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                result => {
                    self.job = None;
                    self.notice = Some(result.map(|text| text.unwrap()));
                }
            }
        }
    }

    pub(super) fn draw(&mut self, ui: &mut Ui, state: &EditorState) {
        let busy = self.job.is_some();
        ui.add_enabled_ui(!busy, |ui| {
            let mut run = |ui: &mut Ui| {
                folder_field(ui, "Run folder", &mut self.path, "Player output folder")
            };
            let mut reference = |ui: &mut Ui| {
                folder_field(
                    ui,
                    "Reference folder",
                    &mut self.reference,
                    "Reference folder (optional)",
                )
            };
            let changed = if ui.available_width() >= 820. {
                ui.columns(2, |cols| {
                    let (a, b) = cols.split_at_mut(1);
                    (run(&mut a[0]), reference(&mut b[0]))
                })
            } else {
                (run(ui), reference(ui))
            };
            if changed.0 || changed.1 {
                self.stale = true;
                self.notice = None;
            }
        });
        ui.horizontal_wrapped(|ui| self.actions(ui, state, busy));
        if self.stale && self.review.is_some() {
            ui.colored_label(
                GOLD,
                "Showing the previous run. Load the folders to update.",
            );
        }
        if let Some(status) = &self.notice {
            match status {
                Ok(s) => {
                    ui.colored_label(GREEN, s);
                }
                Err(e) => {
                    ui.colored_label(GOLD, *e);
                }
            }
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                if let Some(review) = &mut self.review {
                    review.details(ui);
                } else {
                    ui.strong("Inspect a fixed-step replay");
                    ui.label("Paste the output folder or report.json. Add a reference to compare steps and captured frames.");
                    ui.monospace("xgc-player <project> <steps> --replay <input> <new-folder>");
                }
            });
    }

    fn actions(&mut self, ui: &mut Ui, state: &EditorState, busy: bool) {
        if ui
            .add_enabled(!busy, egui::Button::new("Load Run"))
            .clicked()
        {
            match Review::read(&self.path, &self.reference) {
                Ok(review) => {
                    self.review = Some(Box::new(review));
                    self.notice = None;
                    self.bundle = None;
                    self.stale = false;
                }
                Err(e) => {
                    self.stale = true;
                    self.notice = Some(Err(e));
                }
            }
        }
        let Some(review) = &self.review else { return };
        if busy {
            ui.spinner();
            if ui.button("Stop Replay").clicked() {
                self.job = None;
                self.notice = Some(Err("Replay stopped. The recorded run was kept."));
            }
        } else {
            let export = ui
                .add_enabled(!self.stale, egui::Button::new("Export Case"))
                .on_hover_text("Save the input prefix and report hashes in a new local folder.");
            let run = ui.add_enabled(!self.stale,egui::Button::new("Run Prefix"))
                .on_hover_text("Replay the saved project in a separate CPU player using fresh automation data.");
            if export.clicked() || run.clicked() {
                let result = review.export(state).and_then(|dir| {
                    self.bundle = Some(dir.clone());
                    if run.clicked() {
                        self.job = Some(Job::start(state, review, &dir)?);
                        ui.ctx().request_repaint();
                        Ok("Running a separate player".into())
                    } else {
                        Ok("Saved a local reproduction".into())
                    }
                });
                self.notice = Some(result);
            }
        }
        if let Some(dir) = &self.bundle {
            if ui.button("Copy Folder").clicked() {
                ui.ctx().copy_text(crate::app::project::display_path(dir));
            }
        }
        if let Some((step, _)) = review.difference {
            ui.colored_label(GOLD, format!("Diverged at step {step}"));
        }
    }
}
