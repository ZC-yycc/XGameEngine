//! stdout 保留完整构建日志，stderr 中的进度记录边读边通知窗口。两条管道必须同时消费。
use super::{
    task::{Action, Outcome},
    theme::*,
};
use eframe::egui::{self, Ui};
use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
};
use xgc_host::build_progress::{Audit, Event, Stage, PREFIX};

pub(super) struct Job {
    pub(super) worker: JoinHandle<Result<Outcome, String>>,
    receive: Receiver<Stage>,
    current: Option<Stage>,
}

impl Job {
    pub(super) fn new(mut cmd: Command, action: Action) -> Self {
        let (send, receive) = mpsc::channel();
        let worker = thread::spawn(move || {
            let mut child = cmd
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|_| "Could not start xgc.exe. Check the installation.")?;
            let pipe = child.stderr.take().unwrap();
            let diagnostics = thread::spawn(move || read_events(BufReader::new(pipe), send));
            let output = child.wait_with_output();
            let (progress, errors) = diagnostics
                .join()
                .map_err(|_| "Build diagnostics interrupted.")?
                .map_err(|_| "Could not read build diagnostics. Check the output folder.")?;
            let mut output = output.map_err(|_| "Build interrupted. Check the output folder.")?;
            output.stderr = errors;
            Outcome::read(output, action, progress)
        });
        Self {
            worker,
            receive,
            current: None,
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui) {
        if let Some(stage) = self.receive.try_iter().last() {
            self.current = Some(stage);
        }
        ui.horizontal(|ui| {
            ui.spinner();
            ui.strong(match self.current {
                None => "Starting build tools…",
                Some(Stage::Prepare) => "Checking output and profile…",
                Some(Stage::Check) => "Checking project…",
                Some(Stage::Package) => "Packaging game…",
                Some(Stage::TestLaunch) => "Testing game launch…",
                Some(Stage::Publish) => "Publishing verified build…",
            });
        });
    }
}

#[derive(Default)]
pub(super) struct Progress {
    stages: Vec<Stage>,
    audit: Audit,
    show_resolved: bool,
    selected: Option<usize>,
}

fn read_events(
    mut reader: impl BufRead,
    send: Sender<Stage>,
) -> std::io::Result<(Progress, Vec<u8>)> {
    let mut progress = Progress::default();
    let mut errors = Vec::new();
    let mut bytes = Vec::new();
    while reader.read_until(b'\n', &mut bytes)? > 0 {
        let event = bytes
            .strip_prefix(PREFIX.as_bytes())
            .and_then(|line| serde_json::from_slice(line).ok());
        match event {
            Some(Event::Started(stage)) => {
                progress.stages.push(stage);
                let _ = send.send(stage);
            }
            Some(Event::Checked(audit)) => progress.audit = audit,
            None => errors.extend_from_slice(&bytes),
        }
        bytes.clear();
    }
    Ok((progress, errors))
}

fn label(stage: Stage) -> &'static str {
    match stage {
        Stage::Prepare => "Prepare",
        Stage::Check => "Check",
        Stage::Package => "Package",
        Stage::TestLaunch => "Test launch",
        Stage::Publish => "Publish",
    }
}

impl Progress {
    pub(super) fn completed(&self, action: &Action) -> bool {
        match action {
            Action::Check => self.stages == [Stage::Check],
            Action::Build => {
                self.stages
                    == [
                        Stage::Prepare,
                        Stage::Check,
                        Stage::Package,
                        Stage::TestLaunch,
                        Stage::Publish,
                    ]
            }
        }
    }

    pub(super) fn status(&self, ui: &mut Ui, ok: bool) {
        if !ok {
            if let Some(stage) = self.stages.last() {
                ui.colored_label(GOLD, format!("Failed at {}", label(*stage)));
            }
        } else if self.stages.len() > 1 {
            ui.separator();
            for stage in self.stages.iter().skip(1) {
                ui.colored_label(GREEN, label(*stage));
            }
        }
    }

    pub(super) fn reference(&self, index: usize) -> Option<&xgc_host::build_progress::Reference> {
        self.audit.references.get(index)
    }

    pub(super) fn references(&mut self, ui: &mut Ui) -> Option<usize> {
        let mut locate = None;
        for (code, source) in &self.audit.issues {
            ui.label(format!("[{code}]  {source}"));
        }
        let refs = &self.audit.references;
        for (index, r) in refs
            .iter()
            .enumerate()
            .filter(|(_, r)| r.resolved.is_none())
        {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(GOLD, format!("Missing {}", r.kind.to_ascii_lowercase()));
                ui.label(format!("{}   #{}   {}", r.document, r.entity, r.field));
                ui.label(&r.value);
                if super::locate::button(ui, r) {
                    locate = Some(index);
                }
                if ui.small_button("Copy reference").clicked() {
                    ui.ctx().copy_text(r.value.clone());
                }
            });
        }
        let count = refs.iter().filter(|r| r.resolved.is_some()).count();
        if count > 0 {
            ui.checkbox(
                &mut self.show_resolved,
                format!("Resolved references  {count}"),
            );
            if self.show_resolved {
                for (index, r) in refs.iter().enumerate() {
                    let Some(path) = &r.resolved else { continue };
                    let name = path.rsplit('/').next().unwrap_or(path);
                    let active = self.selected == Some(index);
                    let source = format!("{}   #{}   {}", r.document, r.entity, r.field);
                    let (rect, response) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 24.),
                        egui::Sense::click(),
                    );
                    let response = response
                        .on_hover_text(format!("{}\n{source}\n{}\n{path}", r.kind, r.value));
                    if active || response.hovered() || response.has_focus() {
                        ui.painter().rect_filled(
                            rect,
                            2.,
                            if active || response.has_focus() {
                                BLUE.gamma_multiply(0.32)
                            } else {
                                FIELD
                            },
                        );
                    }
                    let mut row = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    row.style_mut().interaction.selectable_labels = false;
                    row.add_sized(
                        [rect.width() * 0.38, 23.],
                        egui::Label::new(egui::RichText::new(name).color(INK))
                            .truncate()
                            .halign(egui::Align::Min),
                    );
                    row.add(egui::Label::new(egui::RichText::new(&source).color(MUTED)).truncate());
                    if response.clicked() {
                        self.selected = (!active).then_some(index);
                    }
                    if active {
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(MUTED, &r.kind);
                            if super::locate::button(ui, r) {
                                locate = Some(index);
                            }
                            if ui.small_button("Copy path").clicked() {
                                ui.ctx().copy_text(path.clone());
                            }
                            if ui.small_button("Copy reference").clicked() {
                                ui.ctx().copy_text(r.value.clone());
                            }
                        });
                        ui.label(path);
                        ui.label(&r.value);
                        ui.separator();
                    }
                }
            }
        }
        locate
    }
}
