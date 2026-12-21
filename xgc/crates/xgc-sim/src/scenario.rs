//! 场景 / trace 数据模型：确定性重放的输入输出只有这几份 serde 结构。

use serde::{Deserialize, Serialize};
use xgc_world::{Command, WorldData};

pub const TRACE_FORMAT_VERSION: u32 = 1;

pub(crate) fn default_fixed_dt() -> f32 {
    1.0 / 60.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameCommands {
    pub frame: u64,
    pub commands: Vec<Command>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scenario {
    pub initial: WorldData,
    pub frames: u64,
    #[serde(default = "default_fixed_dt")]
    pub fixed_dt: f32,
    pub commands: Vec<FrameCommands>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameRecord {
    pub frame: u64,
    pub revision: u64,
    pub state_hash: u64,
    pub entities: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trace {
    pub format_version: u32,
    pub frames: Vec<FrameRecord>,
}

/// 首次写回放时预留的帧数：`FrameRecord` 在 64 位下 32 B，1024 帧 = 32 KiB。
///
/// 为什么预留：`step` 每帧推一条记录，稳态量测窗口（预热 8 帧后的 60 帧，记录从
/// 第 9 条推到第 68 条）会让空 `Vec` 再扩容 4 次：容量 16→32→64→128 帧
/// （512+1,024+2,048+4,096 = 7,680 B；前两次 128/256 B 已被预热帧吸收），把整帧
/// 稳态分配从 434 抬到 438。只在真正写回放时预留，避免游戏宿主的 `advance_with`
/// 为从未使用的回放缓冲分配内存。超过 1024 帧时仍按 `Vec` 原规则增长，不改变回放格式。
const TRACE_INITIAL_FRAMES: usize = 1024;

impl Trace {
    pub(crate) fn new() -> Self {
        Self {
            format_version: TRACE_FORMAT_VERSION,
            frames: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, record: FrameRecord) {
        if self.frames.is_empty() {
            self.frames.reserve(TRACE_INITIAL_FRAMES);
        }
        self.frames.push(record);
    }
}
