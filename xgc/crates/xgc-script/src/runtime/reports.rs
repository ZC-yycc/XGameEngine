//! 首错决定本帧的返回值。编辑器可另行订阅结构化明细，普通运行不收集历史。
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use xgc_base::EntityId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ScriptHook {
    Start,
    Update,
    FixedUpdate,
    PausedUpdate,
    Destroy,
    CollisionEnter,
    CollisionExit,
    Animation,
    Batch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScriptPhase {
    Mount,
    Mounted,
    Hook(ScriptHook),
    HookRecovered(ScriptHook),
    ReloadFailed,
    Reloaded,
}

pub struct ScriptNotice {
    pub phase: ScriptPhase,
    /// 批回调属于整个模块，不能归责于第一个成员。
    pub entity: Option<EntityId>,
    /// 对应原始 Script.paths 下标，包括被跳过的空项。批回调无独占槽位。
    pub slot: Option<usize>,
    pub reference: String,
    pub active: Option<String>,
    pub attempted: Option<String>,
    pub line_text: Option<String>,
    /// 已挂载模块固定到装载时的文件，重载时即使新增同名文件也不能改指。
    pub source: Option<PathBuf>,
    pub line: Option<usize>,
    pub message: String,
}

/// 完整原文只随订阅中的 VM 生存。历史事件只存摘要和一行节选。
pub(super) struct Revision {
    text: String,
    digest: String,
}

pub(super) struct Attempt {
    enabled: bool,
    pub revision: Option<Box<Revision>>,
}

impl Attempt {
    pub fn capture(&mut self, text: &str) {
        if self.enabled {
            self.revision = Some(Box::new(Revision {
                digest: xgc_asset::content_digest(text.as_bytes()),
                text: text.to_owned(),
            }));
        }
    }
}

#[derive(Default)]
pub(super) struct Trace<'a> {
    pub source: Option<&'a Path>,
    pub active: Option<&'a Revision>,
    pub attempted: Option<&'a Revision>,
}

#[derive(Default)]
pub(super) struct Reports {
    pub(super) profiling: bool,
    pub(super) slowest: Option<HookCost>,
    pub(super) first: Option<String>,
    pub(super) pending: Option<VecDeque<ScriptNotice>>,
}

impl Reports {
    pub(super) fn attempt(&self) -> Attempt {
        Attempt {
            enabled: self.pending.is_some(),
            revision: None,
        }
    }

    pub(super) fn record(
        &mut self,
        phase: ScriptPhase,
        owner: Option<(EntityId, usize)>,
        path: &str,
        trace: Trace<'_>,
        message: &str,
    ) {
        let Some(queue) = &mut self.pending else {
            return;
        };
        if queue.len() == 256 {
            queue.pop_front();
        }
        let line = location(message);
        let code = if matches!(phase, ScriptPhase::Hook(_)) {
            trace.active
        } else {
            trace.attempted
        };
        let line_text = line.zip(code).and_then(|(n, revision)| {
            let text = revision.text.split('\n').nth(n - 1)?.trim_end_matches('\r');
            let mut excerpt = text.chars().take(512).collect::<String>();
            if excerpt.len() < text.len() {
                excerpt.push('…');
            }
            Some(excerpt)
        });
        queue.push_back(ScriptNotice {
            phase,
            entity: owner.map(|(entity, _)| entity),
            slot: owner.map(|(_, slot)| slot),
            source: trace.source.map(Path::to_path_buf),
            active: trace.active.map(|r| r.digest.clone()),
            attempted: trace.attempted.map(|r| r.digest.clone()),
            reference: path.to_owned(),
            line,
            line_text,
            message: message.to_owned(),
        });
    }

    pub(super) fn mount_error(
        &mut self,
        phase: ScriptPhase,
        path: &str,
        (entity, slot): (EntityId, usize),
        trace: Trace<'_>,
        err: String,
    ) -> String {
        self.record(phase, Some((entity, slot)), path, trace, &err);
        format!("脚本 {path} 实体 {entity}：{err}")
    }
}

// Lua 5.4 的语法错误带 chunk 位置，回调错误常只在栈中给出位置。
// 路径可能已被 Lua 截短，实体和资源身份始终取自挂载本身。
fn location(message: &str) -> Option<usize> {
    message.lines().find_map(|line| {
        let (_, chunk) = line.split_once("[string \"")?;
        let (_, tail) = chunk.split_once("\"]:")?;
        tail.split_once(':')?.0.parse().ok().filter(|n| *n > 0)
    })
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HookCost {
    pub duration: std::time::Duration,
    pub entity: Option<EntityId>,
    pub slot: Option<usize>,
    pub path: String,
    // 离线捕获只带脚本引用。工作机路径不能进入报告。
    #[serde(skip)]
    pub source: PathBuf,
    pub hook: ScriptHook,
}

impl Reports {
    pub(super) fn start_hook(&self) -> Option<std::time::Instant> {
        self.profiling.then(std::time::Instant::now)
    }
    pub(super) fn record_hook(
        &mut self,
        start: std::time::Instant,
        owner: Option<(EntityId, usize)>,
        path: &str,
        source: &Path,
        hook: ScriptHook,
    ) {
        let duration = start.elapsed();
        if self
            .slowest
            .as_ref()
            .is_none_or(|previous| duration > previous.duration)
        {
            self.slowest = Some(HookCost {
                duration,
                entity: owner.map(|p| p.0),
                slot: owner.map(|p| p.1),
                path: path.to_owned(),
                source: source.to_owned(),
                hook,
            });
        }
    }
}
