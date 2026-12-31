//! stdout 保留完整构建日志，stderr 中的进度记录边读边通知窗口。两条管道必须同时消费。
use super::{Action, Outcome};
use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
};
use xgc_host::build_progress::{Audit, Event, Stage, PREFIX};

pub(crate) struct Job {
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

    pub(crate) fn stage(&mut self) -> Option<Stage> {
        if let Some(stage) = self.receive.try_iter().last() {
            self.current = Some(stage);
        }
        self.current
    }
}
#[derive(Default)]
pub(crate) struct Progress {
    checked: bool,
    invalid: bool,
    pub(crate) stages: Vec<Stage>,
    pub(crate) audit: Audit,
    pub(crate) show_resolved: bool,
    pub(crate) selected: Option<usize>,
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
            Some(Event::Checked(audit)) => {
                if progress.checked || progress.stages.last() != Some(&Stage::Check) {
                    progress.invalid = true;
                } else {
                    progress.checked = true;
                    progress.audit = audit;
                }
            }
            None => {
                progress.invalid |= bytes.starts_with(PREFIX.as_bytes());
                errors.extend_from_slice(&bytes);
            }
        }
        bytes.clear();
    }
    Ok((progress, errors))
}

impl Progress {
    pub(super) fn completed(&self, action: &Action) -> bool {
        if !self.checked || self.invalid {
            return false;
        }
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
}

#[test]
fn settings_guard_requires_one_audit_during_check() {
    let line = |e: Event| format!("{PREFIX}{}\n", serde_json::to_string(&e).unwrap());
    let check = line(Event::Started(Stage::Check));
    let audit = line(Event::Checked(Audit::default()));
    let valid = |lines: String| {
        let (send, _) = mpsc::channel();
        let (report, _) = read_events(lines.as_bytes(), send).unwrap();
        report.completed(&Action::Check)
    };
    assert!(valid(format!("{check}{audit}")));
    assert!(
        !valid(check.clone()),
        "只收到启动通知就把缺失的检查报告视为成功"
    );
    assert!(!valid(format!("{audit}{check}")));
    assert!(!valid(format!("{check}{audit}{audit}")));
    assert!(!valid(format!("{check}{audit}{PREFIX}broken\n")));
}
