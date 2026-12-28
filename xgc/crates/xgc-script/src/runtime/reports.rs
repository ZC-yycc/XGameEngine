//! 首错决定本帧的返回值。编辑器可另行订阅结构化明细，普通运行不收集历史。
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use xgc_base::EntityId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScriptPhase {
    Mount,
    Hook,
    ReloadFailed,
    Reloaded,
}

pub struct ScriptNotice {
    pub phase: ScriptPhase,
    /// 批回调属于整个模块，不能归责于第一个成员。
    pub entity: Option<EntityId>,
    pub reference: String,
    /// 已挂载模块固定到装载时的文件，重载时即使新增同名文件也不能改指。
    pub source: Option<PathBuf>,
    pub line: Option<usize>,
    pub message: String,
}

#[derive(Default)]
pub(super) struct Reports {
    pub(super) first: Option<String>,
    pub(super) pending: Option<VecDeque<ScriptNotice>>,
}

impl Reports {
    pub(super) fn record(
        &mut self,
        phase: ScriptPhase,
        entity: Option<EntityId>,
        path: &str,
        source: Option<&Path>,
        message: &str,
    ) {
        let Some(queue) = &mut self.pending else {
            return;
        };
        if queue.len() == 256 {
            queue.pop_front();
        }
        queue.push_back(ScriptNotice {
            phase,
            entity,
            source: source.map(Path::to_path_buf),
            reference: path.to_owned(),
            line: location(message),
            message: message.to_owned(),
        });
    }

    pub(super) fn mount_error(
        &mut self,
        phase: ScriptPhase,
        path: &str,
        entity: EntityId,
        source: Option<&Path>,
        err: String,
    ) -> String {
        self.record(phase, Some(entity), path, source, &err);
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
