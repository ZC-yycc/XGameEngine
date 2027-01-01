//! 在同一进程的运动序列中，间隔回到同一姿态。读回帧不做性能统计。
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use xgc_render::RigidFrameProbe;

pub(super) struct Checkpoints {
    interval: usize,
    phase: usize,
    seen: HashSet<String>,
    output: File,
}

impl Checkpoints {
    pub(super) fn new(path: &Path, key: Option<&str>, interval: usize) -> Self {
        let phase = key
            .and_then(|key| key.strip_prefix("1024-"))
            .and_then(|raw| raw.parse().ok())
            .expect("重复姿态需要 1024 阴影和确定相位");
        assert!(phase < 4 && interval >= 4);
        Self {
            interval,
            phase,
            seen: HashSet::new(),
            output: File::create_new(path.with_extension("checkpoints")).unwrap(),
        }
    }

    pub(super) fn pose(&self, frame: usize) -> Option<usize> {
        (frame % self.interval == self.phase).then_some(self.phase)
    }

    pub(super) fn record(
        &mut self,
        dir: &Path,
        frame: usize,
        probe: &RigidFrameProbe,
        rgba: &[u8],
    ) {
        assert_eq!(probe.shadow_size, 1024);
        let mut files = std::collections::BTreeMap::new();
        for (name, data) in [
            ("frame", probe.frame.as_slice()),
            ("instances", &probe.instances),
            ("casters", &probe.casters),
            ("depth", &probe.depth),
            ("hdr", &probe.hdr),
            ("rgba", rgba),
        ] {
            let digest = xgc_asset::content_digest(data);
            let filename = format!("{digest}.{name}");
            if self.seen.insert(filename.clone()) {
                fs::write(dir.join(&filename), data).unwrap();
            }
            files.insert(name, filename);
        }
        let row = serde_json::json!({"frame":frame, "files":files});
        writeln!(&mut self.output, "{row}").unwrap();
    }
}
