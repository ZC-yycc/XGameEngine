//! 回放期间单独订阅首个运行故障。普通玩家进程没有诊断写入。
use super::{trace_error, Replay};
use crate::{LoadedScene, SceneSource};
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};
use xgc_asset::content_digest;
use xgc_host::{
    window::report::{Code, Fault, Frame, Mode, Report, Source},
    ScriptPhase, ScriptedRunner,
};

pub(super) fn start(out: &Path, frames: u64, mode: Mode, clean: String) -> Result<Report, String> {
    let player = std::env::current_exe()
        .and_then(fs::read)
        .map_err(trace_error)?;
    File::create_new(out.join("input.txt"))
        .and_then(|mut f| f.write_all(clean.as_bytes()))
        .map_err(trace_error)?;
    Ok(Report {
        version: 1,
        mode,
        source: None,
        manifest: None,
        player: content_digest(&player),
        scene: None,
        initial: None,
        input: content_digest(clean.as_bytes()),
        trace: String::new(),
        poses: String::new(),
        frames,
        completed: 0,
        success: false,
        first: None,
        device: None,
        captures: Vec::new(),
    })
}

impl Replay {
    pub(crate) fn bind(&mut self, loaded: &LoadedScene) -> Result<(), String> {
        let (source, digest) = match &loaded.source {
            SceneSource::Project(session, _) => {
                let data = serde_json::to_vec(session.manifest()).map_err(|err| err.to_string())?;
                (Source::Project, content_digest(&data))
            }
            SceneSource::Cooked(session) => (Source::Package, session.manifest_digest()?),
        };
        self.report.source = Some(source);
        self.report.manifest = Some(digest);
        self.report.scene = Some(content_digest(loaded.scene.as_bytes()));
        Ok(())
    }

    pub(crate) fn observe(&mut self, step: u64, runner: &mut ScriptedRunner) {
        for notice in runner.drain_script_notices() {
            let code = match notice.phase {
                ScriptPhase::Mount => Code::ScriptMount,
                ScriptPhase::Hook(_) => Code::ScriptHook,
                ScriptPhase::ReloadFailed => Code::ScriptReload,
                _ => continue,
            };
            self.report.first.get_or_insert(Fault {
                step,
                code,
                entity: notice.entity.map(|id| id.raw()),
                slot: notice.slot,
                line: notice.line,
            });
        }
        if runner.failed_scene_switches() > 0 {
            self.fault(step, Code::SceneLoad);
        }
    }

    fn fault(&mut self, step: u64, code: Code) {
        self.report.first.get_or_insert(Fault {
            step,
            code,
            entity: None,
            slot: None,
            line: None,
        });
    }

    pub(crate) fn finish(mut self, success: bool) -> Result<(), String> {
        self.trace.flush().map_err(trace_error)?;
        self.poses.file.flush().map_err(trace_error)?;
        let report = &mut self.report;
        report.success = success && report.completed == report.frames;
        if !report.success {
            let (step, code) = if report.initial.is_none() {
                (0, Code::Startup)
            } else if self.attempted > report.completed {
                (self.attempted, Code::Step)
            } else {
                (report.completed, Code::Output)
            };
            self.fault(step, code);
        }
        let report = &mut self.report;
        let digest = |file: &str| {
            fs::read(self.out.join(file))
                .map(|bytes| content_digest(&bytes))
                .map_err(trace_error)
        };
        report.trace = digest("trace.txt")?;
        report.poses = digest("poses.txt")?;
        if self.out.join("gpu.txt").is_file() {
            report.device = Some(digest("gpu.txt")?);
        }
        for step in self.captures {
            let name = format!("frame-{step}.png");
            if self.out.join(&name).is_file() {
                report.captures.push(Frame {
                    step,
                    png: digest(&name)?,
                });
            }
        }
        let body = serde_json::to_vec_pretty(report).map_err(|err| err.to_string())?;
        File::create_new(self.out.join("report.json"))
            .and_then(|mut f| f.write_all(&body))
            .map_err(trace_error)
    }
}
// 对称位移的两个实测帧有相同的世界摘要。单列有序局部变换，保留原轨迹的外部契约。
pub(super) struct Poses {
    file: std::io::BufWriter<File>,
    rows: Vec<(u64, xgc_world::Transform)>,
    bytes: Vec<u8>,
}
impl Poses {
    pub(super) fn open(out: &Path) -> Result<Self, String> {
        let file = File::create_new(out.join("poses.txt")).map_err(trace_error)?;
        Ok(Self {
            file: std::io::BufWriter::new(file),
            rows: Vec::new(),
            bytes: Vec::new(),
        })
    }
    pub(super) fn record(&mut self, world: &xgc_world::World) -> Result<(), String> {
        self.rows.clear();
        world.for_each::<xgc_world::Transform>(|key, t| {
            if let Some(id) = world.entity(key) {
                self.rows.push((id.raw(), *t));
            }
        });
        self.rows.sort_unstable_by_key(|row| row.0);
        self.bytes.clear();
        for (id, t) in &self.rows {
            self.bytes.extend(id.to_le_bytes());
            for part in t.position.iter().chain(&t.rotation).chain(&t.scale) {
                self.bytes.extend(part.to_le_bytes());
            }
        }
        writeln!(self.file, "{}", content_digest(&self.bytes)).map_err(trace_error)
    }
}
