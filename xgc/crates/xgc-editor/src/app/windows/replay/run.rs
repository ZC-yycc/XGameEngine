//! 复验只运行与编辑器一起安装的播放器。输入和输出均在新目录，不传入任何插件授权。
use super::{
    data::{Result, Run},
    Review,
};
use crate::EditorState;
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use xgc_asset::content_digest;
use xgc_host::window::report::Source;

const FAILED: &str = "Cannot create a local reproduction. Check the temporary folder.";
fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    File::create_new(path)
        .and_then(|mut f| f.write_all(bytes))
        .map_err(|_| FAILED)
}
impl Review {
    pub fn export(&self, state: &EditorState) -> Result<PathBuf> {
        let root = std::env::temp_dir().canonicalize().map_err(|_| FAILED)?;
        if state
            .project_root()
            .and_then(|p| p.canonicalize().ok())
            .is_some_and(|project| root.starts_with(project))
            || root.starts_with(&self.run.folder)
            || self
                .reference
                .as_ref()
                .is_some_and(|r| root.starts_with(&r.folder))
        {
            return Err("Choose a temporary directory outside the project and replay folders.");
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| FAILED)?
            .as_nanos();
        let dir = root.join(format!("xgc-repro-{}-{stamp}", std::process::id()));
        let input = self.run.recording.through(self.end).ok_or(FAILED)?;
        let summary = serde_json::json!({
            "through":self.end,
            "prefix":content_digest(input.as_bytes()),
            "run":self.run.report,
            "reference":self.reference.as_ref().map(|r|&r.report),
            "difference":self.difference,
            "image_change":self.image_change,
        });
        fs::create_dir(&dir).map_err(|_| FAILED)?;
        write(&dir.join("input.txt"), input.as_bytes())?;
        write(&dir.join("case.json"), summary.to_string().as_bytes())?;
        Ok(dir)
    }
}

pub(super) struct Job {
    child: Child,
    started: Instant,
    out: PathBuf,
}

impl Job {
    pub fn start(state: &EditorState, review: &Review, dir: &Path) -> Result<Self> {
        if state.is_playing() || state.is_dirty() {
            return Err("Stop Play and save the current project before running a replay.");
        }
        let project = state
            .project
            .as_ref()
            .ok_or("Open the source project first.")?;
        let report = &review.run.report;
        if report.source != Some(Source::Project) {
            return Err(
                "Use the matching standalone player to rerun a package or startup failure.",
            );
        }
        let manifest = project.manifest();
        if !manifest.native_plugins.is_empty() {
            return Err("Native plugins require explicit authorization in the standalone player.");
        }
        let data = serde_json::to_vec(manifest).map_err(|_| FAILED)?;
        if report.manifest.as_ref() != Some(&content_digest(&data)) {
            return Err("Open the project with the matching manifest.");
        }
        let file = manifest
            .scene_catalog
            .files
            .iter()
            .find(|file| report.scene.as_ref() == Some(&content_digest(file.scene.as_bytes())))
            .ok_or("The recorded scene is not registered here.")?;
        let exe = std::env::current_exe().map_err(|_| FAILED)?;
        #[cfg(test)]
        let exe = std::env::var_os("XGC_PLAYER")
            .map(PathBuf::from)
            .unwrap_or(exe);
        let player = exe.with_file_name(format!("xgc-player{}", std::env::consts::EXE_SUFFIX));
        if !fs::read(&player).is_ok_and(|raw| content_digest(&raw) == report.player) {
            return Err("Install the matching xgc-player beside this editor.");
        }
        let out = dir.join("result");
        let mut cmd = Command::new(player);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        // 每次复验从空自动化存档起步。玩家和工作区本身的存档都不可被复验触碰。
        let user = dir.join("session");
        fs::create_dir(&user).map_err(|_| FAILED)?;
        let child = cmd
            .arg(project.manifest_path())
            .arg(review.end.to_string())
            .arg("--scene")
            .arg(&file.world)
            .arg("--replay")
            .arg(dir.join("input.txt"))
            .arg(&out)
            .env("LOCALAPPDATA", &user)
            .env("XDG_DATA_HOME", &user)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Could not start the local player.")?;
        Ok(Self {
            child,
            started: Instant::now(),
            out,
        })
    }
    pub fn check(&mut self, review: &Review) -> Result<Option<String>> {
        if let Some(status) = self
            .child
            .try_wait()
            .map_err(|_| "Cannot check the replay process.")?
        {
            let result = Run::open(self.out.to_str().ok_or(FAILED)?)?;
            if status.success() != result.report.success
                || !result.prefix_matches(&review.run, review.end)
            {
                return Err("Rerun differs. Load the result folder to inspect the new trace.");
            }
            return Ok(Some(format!(
                "CPU rerun matched through step {}",
                review.end
            )));
        }
        if self.started.elapsed() > Duration::from_secs(120) {
            return Err("The local replay exceeded two minutes.");
        }
        Ok(None)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
