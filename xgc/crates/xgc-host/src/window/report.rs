//! 本地回放的公开证据只含结构化结果和内容摘要，不收集命令行、路径、脚本原文或授权。
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Source {
    Project,
    Package,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Mode {
    Cpu,
    Offscreen,
    Window,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Code {
    Startup,
    SceneLoad,
    ScriptMount,
    ScriptHook,
    ScriptReload,
    Step,
    Output,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Fault {
    pub step: u64,
    pub code: Code,
    pub entity: Option<u64>,
    pub slot: Option<usize>,
    pub line: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub step: u64,
    pub png: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub version: u32,
    pub source: Option<Source>,
    pub mode: Mode,
    pub manifest: Option<String>,
    pub player: String,
    pub scene: Option<String>,
    pub initial: Option<u64>,
    pub input: String,
    pub trace: String,
    pub poses: String,
    pub frames: u64,
    pub completed: u64,
    pub success: bool,
    pub first: Option<Fault>,
    pub device: Option<String>,
    pub captures: Vec<Frame>,
}

pub const HEADER: &str =
    "step\tgeneration\tscene\tentities\tworld_hash\tpcm_samples\tpcm_nonzero\tpcm_hash";
