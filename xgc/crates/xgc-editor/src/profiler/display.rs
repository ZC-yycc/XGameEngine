//! S6 只读时间轴。显式缺测仍占一个呈现编号，不能用相邻帧补齐。
use serde::Deserialize;
use std::{io::Read, ops::Range, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub format: String,
    pub run: String,
    pub pid: u32,
    pub binary: String,
    pub log: String,
    pub refresh: u64,
    pub frames: Vec<Present>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Present {
    pub present_id: usize,
    pub update: u64,
    pub tessellation: u64,
    pub painter: u64,
    pub submit: u64,
    pub present: u64,
    pub gpu: u64,
    pub composition: u64,
    pub present_to_queue_upper: u64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub pixel: Option<[u64; 2]>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub after_queue: Option<[u64; 2]>,
}

impl Report {
    fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        let r: Self = serde_json::from_slice(bytes)
            .map_err(|_| "Invalid S6 report. Check the JSON export.")?;
        let identity = |s: &str| s.len() == 64 && s.bytes().all(|x| x.is_ascii_hexdigit());
        let valid = ["stages", "continuous", "immediate", "mailbox"]
            .iter()
            .any(|kind| (1..=5).any(|i| r.run == format!("{kind}-{i}.log")));
        if r.format != "xgc-s6-1"
            || !valid
            || r.pid == 0
            || !identity(&r.binary)
            || !identity(&r.log)
            || !(1..=1_000_000_000).contains(&r.refresh)
        {
            return Err("Missing or invalid capture identity.");
        }
        let expected = if r.run.starts_with("continuous-") {
            60
        } else {
            30
        };
        if r.frames.len() != expected {
            return Err("Incomplete capture. Check the source archive.");
        }
        for (index, f) in r.frames.iter().enumerate() {
            if f.present_id != index + 1
                || f.update == 0
                || f.gpu < f.composition
                || f.gpu == 0
                || f.painter == 0
                || f.submit
                    .checked_add(f.present)
                    .is_none_or(|t| t > f.painter)
            {
                return Err("Invalid timing or present ID. Export the capture again.");
            }
            match (f.pixel, f.after_queue) {
                (None, None) => {}
                (Some([a, b]), Some([c, d]))
                    if a > 0
                        && a <= b
                        && c <= d
                        // 两个下界之差由队列上界确定，负值截断为零。
                        // 校时区间可能始于呈现调用之前，故 d 可超过 b。
                        && c == a.saturating_sub(f.present_to_queue_upper)
                        && d >= b.saturating_sub(f.present_to_queue_upper) => {}
                _ => return Err("Invalid first pixel or queue timing bounds."),
            }
        }
        Ok(r)
    }
    fn read(path: &Path) -> Result<Self, &'static str> {
        const LIMIT: u64 = 256 * 1024;
        if !path.is_file() {
            return Err("Choose a local S6 report file.");
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
            .map_err(|_| "Cannot read the selected report.")?;
        if bytes.len() > LIMIT as usize {
            return Err("Report exceeds 256 KiB.");
        }
        Self::parse(&bytes)
    }
}

/// 只有完成身份、时钟和整段编号校验的报告才能作为时间轴打开。
pub struct Trace {
    report: Report,
    index: usize,
    width: usize,
}

impl Trace {
    pub fn open(path: &Path) -> Result<Self, &'static str> {
        let report = Report::read(path)?;
        Ok(Self {
            width: report.frames.len(),
            report,
            index: 0,
        })
    }

    pub fn replace(&mut self, path: &Path) -> Result<(), &'static str> {
        *self = Self::open(path)?;
        Ok(())
    }

    pub fn report(&self) -> &Report {
        &self.report
    }

    pub fn current(&self) -> &Present {
        &self.report.frames[self.index]
    }

    pub fn select(&mut self, present_id: usize) -> bool {
        if !(1..=self.report.frames.len()).contains(&present_id) {
            return false;
        }
        self.index = present_id - 1;
        true
    }

    pub fn measured(&self) -> usize {
        self.report
            .frames
            .iter()
            .filter(|f| f.pixel.is_some())
            .count()
    }

    pub fn peak(&self) -> Option<&Present> {
        self.report
            .frames
            .iter()
            .filter(|f| f.pixel.is_some())
            .max_by_key(|f| f.pixel.map(|p| p[1]))
    }

    pub fn zoom(&mut self, width: usize) {
        self.width = width.clamp(1, self.report.frames.len());
    }

    pub fn visible(&self) -> &[Present] {
        &self.report.frames[range(self.report.frames.len(), self.index, self.width)]
    }
}

fn range(count: usize, index: usize, width: usize) -> Range<usize> {
    if count == 0 {
        return 0..0;
    }
    let width = width.clamp(1, count);
    let first = index.saturating_sub(width / 2).min(count - width);
    first..first + width
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn profile_display_rejects_crossed_bounds_incomplete_or_renumbered_samples() {
        let sample = sample();
        assert!(Report::parse(sample.to_string().as_bytes()).is_ok());
        for (pointer, value) in [
            ("/frames/1/present_id", json!(1)),
            ("/frames/0/pixel", json!([15, 10])),
            ("/frames/1/after_queue", json!(null)),
            ("/frames/3/submit", json!(u64::MAX)),
            ("/binary", json!("")),
            ("/run", json!("continuous-1.log")),
            ("/refresh", json!(u64::MAX)),
        ] {
            let mut changed = sample.clone();
            *changed.pointer_mut(pointer).unwrap() = value;
            assert!(
                Report::parse(changed.to_string().as_bytes()).is_err(),
                "{pointer}"
            );
        }
    }

    fn sample() -> serde_json::Value {
        let frames=(1..=30).map(|id|json!({
            "present_id":id,"update":100,"tessellation":90,"painter":20,"present":10,"submit":5,
            "gpu":8,"composition":2,"present_to_queue_upper":6,"pixel":[31,34],"after_queue":[25,30]
        })).collect::<Vec<_>>();
        json!({"format":"xgc-s6-1","run":"stages-1.log","pid":12,"binary":"a".repeat(64),"log":"c".repeat(64),"refresh":16,"frames":frames})
    }

    #[test]
    fn profile_display_allows_queue_calibration_to_precede_present() {
        // continuity.zip 中 continuous-2.log 第 3 帧的队列下界早于呈现调用 6964 ns。
        let mut data = sample();
        let f = &mut data["frames"][2];
        f["present_to_queue_upper"] = json!(219_921);
        f["pixel"] = json!([17_668_960, 17_678_179]);
        f["after_queue"] = json!([17_449_039, 17_685_143]);
        assert!(Report::parse(data.to_string().as_bytes()).is_ok());
    }

    #[test]
    fn profile_display_refuses_a_shifted_lower_bound() {
        let mut bad = sample();
        bad["frames"][0]["after_queue"] = serde_json::json!([26, 30]);
        assert!(
            Report::parse(bad.to_string().as_bytes()).is_err(),
            "接受了与本帧提交上界不符的下界"
        );
    }

    #[test]
    fn profile_display_refuses_an_impossible_queue_upper_bound() {
        let mut bad = sample();
        bad["frames"][0]["after_queue"] = serde_json::json!([25, 26]);
        assert!(
            Report::parse(bad.to_string().as_bytes()).is_err(),
            "接受了早于推算范围的上界"
        );
    }

    #[test]
    fn profile_display_requires_explicit_missing_samples() {
        let mut bad = sample();
        let f = bad["frames"][0].as_object_mut().unwrap();
        f.remove("pixel");
        f.remove("after_queue");
        assert!(
            Report::parse(bad.to_string().as_bytes()).is_err(),
            "字段遗漏被当成显式缺测"
        );
    }

    #[test]
    fn profile_range_zoom_keeps_selection_and_resets_at_edges() {
        assert_eq!(range(0, 0, 0), 0..0);
        for n in [1, 2, 3, 17, 180] {
            for index in 0..n {
                for size in [1, 2, 3, 30, 45, 90, 180] {
                    let r = range(n, index, size);
                    assert!(r.contains(&index) && r.end <= n);
                    assert_eq!(r.len(), size.min(n));
                }
            }
        }
    }

    #[test]
    fn gaps_stay_addressable_and_failed_open_preserves_the_inspected_frame() {
        let tmp = crate::fixtures::static_project();
        let path = tmp.0.join("report.json");
        let mut data = sample();
        for f in data["frames"].as_array_mut().unwrap() {
            f["pixel"] = json!(null);
            f["after_queue"] = json!(null);
        }
        std::fs::write(&path, data.to_string()).unwrap();
        let mut trace = Trace::open(&path).unwrap();
        assert_eq!(trace.measured(), 0);
        assert!(trace.peak().is_none());
        data["frames"][29]["pixel"] = json!([4, 10]);
        data["frames"][29]["after_queue"] = json!([0, 4]);
        std::fs::write(&path, data.to_string()).unwrap();
        trace.replace(&path).unwrap();
        assert_eq!(trace.peak().unwrap().present_id, 30);
        assert_eq!(trace.measured(), 1);
        assert!(trace.select(29));
        trace.zoom(3);
        assert_eq!(trace.visible()[2].present_id, 30);
        assert!(!trace.select(0) && !trace.select(31));
        std::fs::write(&path, b"{}").unwrap();
        assert!(trace.replace(&path).is_err());
        std::fs::write(&path, vec![0; 256 * 1024 + 1]).unwrap();
        assert!(trace.replace(&path).is_err());
        assert_eq!(trace.current().present_id, 29);
        assert!(trace.current().pixel.is_none());
        trace.zoom(usize::MAX);
        assert_eq!(trace.visible().len(), 30);
    }
}
