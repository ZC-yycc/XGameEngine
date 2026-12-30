//! 只采信同一目录下经摘要和步号复核的输入、轨迹和图形帧。
//! 报告不能指定读取路径，更不能把作者日志原文带到复验目录。
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use xgc_asset::content_digest;
use xgc_host::window::{
    report::{Report, HEADER},
    Recording,
};

pub(super) type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "Invalid replay report. Check the player version and output folder.";
const DIFFERENT: &str = "Files changed or missing. Restore the original run and retry.";

pub(super) struct Run {
    pub folder: PathBuf,
    pub report: Report,
    pub recording: Recording,
    pub steps: Vec<Step>,
}
#[derive(PartialEq, Eq)]
pub(super) struct Step {
    pub scene: String,
    pub generation: u64,
    pub entities: u64,
    pub world: u64,
    pub pose: String,
    pub samples: u64,
    pub nonzero: u64,
    pub pcm: u64,
}
fn bytes(folder: &Path, name: &str, limit: u64) -> Result<Vec<u8>> {
    let path = folder.join(name);
    let meta = fs::symlink_metadata(&path).map_err(|_| DIFFERENT)?;
    if !meta.is_file() || meta.len() > limit {
        return Err(INVALID);
    }
    let mut data = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(limit + 1).read_to_end(&mut data))
        .map_err(|_| DIFFERENT)?;
    if data.len() as u64 != meta.len() {
        return Err(DIFFERENT);
    }
    Ok(data)
}

fn checked(folder: &Path, name: &str, hash: &str, limit: u64) -> Result<Vec<u8>> {
    let buf = bytes(folder, name, limit)?;
    if content_digest(&buf) != hash {
        return Err(DIFFERENT);
    }
    Ok(buf)
}
fn valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit())
}
fn number(s: &str) -> Result<u64> {
    s.parse().map_err(|_| INVALID)
}
fn hash(s: &str) -> Result<u64> {
    if s.len() != 16 {
        return Err(INVALID);
    }
    u64::from_str_radix(s, 16).map_err(|_| INVALID)
}

impl Step {
    fn read(row: &str, index: u64, pose: &str) -> Result<Self> {
        let columns = row.split('\t').collect::<Vec<_>>();
        let [step, generation, scene, count, world, samples, nonzero, pcm] = columns.as_slice()
        else {
            return Err(INVALID);
        };
        if !valid_hash(pose)
            || number(step)? != index
            || scene.len() > 4096
            || !scene.starts_with('"')
            || !scene.ends_with('"')
            || number(nonzero)? > number(samples)?
        {
            return Err(INVALID);
        }
        Ok(Self {
            pose: pose.to_owned(),
            scene: scene.to_string(),
            generation: number(generation)?,
            entities: number(count)?,
            world: hash(world)?,
            samples: number(samples)?,
            nonzero: number(nonzero)?,
            pcm: hash(pcm)?,
        })
    }

    fn difference(&self, other: &Self) -> Option<&'static str> {
        if self.scene != other.scene || self.generation != other.generation {
            Some("Scene")
        } else if self.entities != other.entities {
            Some("Entities")
        } else if self.world != other.world {
            Some("World")
        } else if self.pose != other.pose {
            Some("Transforms")
        } else if self.samples != other.samples
            || self.nonzero != other.nonzero
            || self.pcm != other.pcm
        {
            Some("Audio")
        } else {
            None
        }
    }
}

impl Run {
    pub fn open(root: &str) -> Result<Self> {
        if root.trim().is_empty() {
            return Err("Choose a replay output folder first.");
        }
        let path = Path::new(root.trim().trim_matches('"'));
        let folder = path
            .canonicalize()
            .map_err(|_| "Cannot open the replay output folder.")?;
        let folder = if folder.file_name().is_some_and(|name| name == "report.json") {
            folder.parent().ok_or(INVALID)?.to_owned()
        } else {
            folder
        };
        let report: Report = serde_json::from_slice(&bytes(&folder, "report.json", 2 << 20)?)
            .map_err(|_| INVALID)?;
        if report.version != 1
            || report.completed > report.frames
            || report.frames > 1_000_000
            || (report.success && report.completed != report.frames)
            || (!report.success && report.first.is_none())
            || report
                .first
                .as_ref()
                .is_some_and(|e| e.step > report.frames || e.step > report.completed + 1)
            || !valid_hash(&report.player)
            || report
                .scene
                .iter()
                .chain(&report.manifest)
                .any(|h| !valid_hash(h))
            || (report.completed > 0
                && (report.source.is_none()
                    || report.manifest.is_none()
                    || report.scene.is_none()
                    || report.initial.is_none()))
        {
            return Err(INVALID);
        }
        let input = checked(&folder, "input.txt", &report.input, 8 << 20)?;
        let recording = Recording::parse(std::str::from_utf8(&input).map_err(|_| INVALID)?)
            .map_err(|_| INVALID)?;
        if recording.frames() != report.frames {
            return Err(INVALID);
        }
        let trace = checked(&folder, "trace.txt", &report.trace, 96 << 20)?;
        let mut rows = std::str::from_utf8(&trace).map_err(|_| INVALID)?.lines();
        if rows.next() != Some(HEADER) {
            return Err(INVALID);
        }
        let poses = checked(&folder, "poses.txt", &report.poses, 65_000_000)?;
        let mut digests = std::str::from_utf8(&poses).map_err(|_| INVALID)?.lines();
        let mut steps = Vec::new();
        for row in rows {
            if steps.len() as u64 >= report.completed {
                return Err(INVALID);
            }
            steps.push(Step::read(
                row,
                steps.len() as u64 + 1,
                digests.next().ok_or(INVALID)?,
            )?);
        }
        if digests.next().is_some() || steps.len() as u64 != report.completed {
            return Err(INVALID);
        }
        if let Some(hash) = &report.device {
            checked(&folder, "gpu.txt", hash, 64 << 10)?;
        }
        let mut last = 0;
        for capture in &report.captures {
            if capture.step <= last || capture.step > report.completed || report.device.is_none() {
                return Err(INVALID);
            }
            last = capture.step;
            checked(
                &folder,
                &format!("frame-{last}.png"),
                &capture.png,
                96 << 20,
            )?;
        }
        Ok(Self {
            folder,
            report,
            recording,
            steps,
        })
    }

    pub fn step(&self, n: u64) -> Option<&Step> {
        self.steps.get(n.checked_sub(1)? as usize)
    }

    pub fn mismatch(&self, reference: &Self) -> Option<(u64, &'static str)> {
        for (i, (a, b)) in self.steps.iter().zip(&reference.steps).enumerate() {
            if let Some(kind) = a.difference(b) {
                return Some((i as u64 + 1, kind));
            }
        }
        let end = self.report.completed.min(reference.report.completed);
        (self.report.completed != reference.report.completed).then_some((end + 1, "Length"))
    }

    // 两边采集时机可不同，只比较同一设备记录中实际配对的图像。
    pub fn image_change(&self, reference: &Self) -> Option<u64> {
        if self.report.device.is_none() || self.report.device != reference.report.device {
            return None;
        }
        let mut other = reference.report.captures.iter().peekable();
        for frame in &self.report.captures {
            while other.next_if(|f| f.step < frame.step).is_some() {}
            if let Some(pair) = other.next_if(|f| f.step == frame.step) {
                if pair.png != frame.png {
                    return Some(frame.step);
                }
            }
        }
        None
    }

    pub fn prefix_matches(&self, original: &Self, end: u64) -> bool {
        let rows = original.report.completed.min(end) as usize;
        self.recording.through(end) == original.recording.through(end)
            && self.report.frames == end
            && self.steps == original.steps[..rows]
            && self.report.first == original.report.first.clone().filter(|e| e.step <= end)
            && self.report.manifest == original.report.manifest
            && self.report.scene == original.report.scene
            && self.report.player == original.report.player
            && self.report.initial == original.report.initial
    }
}
