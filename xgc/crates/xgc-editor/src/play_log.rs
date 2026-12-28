//! 诊断只跟随当前工程，独立于 Play 世界、作者历史和磁盘文件。
use crate::{resource_ops::Binding, EditorState, PlaySession};
use std::collections::{HashMap, VecDeque};
use xgc_asset::AssetPaths;
use xgc_base::EntityId;
use xgc_host::{ScriptNotice, ScriptPhase};
use xgc_world::{AudioSource, Material, MeshRenderer, Script, World};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Plugin,
    Startup,
    Missing(Binding),
    Runtime,
    Script(ScriptPhase),
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Plugin => "原生插件",
            Self::Startup => "启动失败",
            Self::Missing(_) => "资源缺失",
            Self::Runtime | Self::Script(ScriptPhase::Hook) => "运行错误",
            Self::Script(ScriptPhase::Mount) => "挂载失败",
            Self::Script(ScriptPhase::ReloadFailed) => "重载失败",
            Self::Script(ScriptPhase::Reloaded) => "已重载",
        }
    }

    pub fn error(self) -> bool {
        self != Self::Script(ScriptPhase::Reloaded)
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Issue {
    pub scene: String,
    pub kind: Kind,
    pub entity: Option<EntityId>,
    pub reference: String,
    pub source: Option<String>,
    pub line: Option<usize>,
    pub message: String,
}

impl Issue {
    /// 停止后字段可能已撤销、重排或删除，不能拿旧下标改现在的内容。
    pub fn binding(&self, state: &EditorState) -> Option<(EntityId, Binding)> {
        let id = self.entity?;
        let slot = match self.kind {
            Kind::Missing(slot) if slot.current(state, id) == Some(&self.reference) => slot,
            Kind::Script(_) => {
                let world = state.world();
                let script = world.get::<Script>(world.key(id)?)?;
                Binding::Script(Some(
                    script.paths.iter().position(|p| p == &self.reference)?,
                ))
            }
            _ => return None,
        };
        Some((id, slot))
    }
}

#[derive(Default)]
pub(crate) struct PlayLog {
    pub entries: VecDeque<(u64, Issue)>,
    pub scene: String,
    pub step: u64,
}

impl PlayLog {
    fn push(&mut self, issue: Issue) {
        if self.entries.len() == 256 {
            self.entries.pop_front();
        }
        self.entries.push_back((self.step, issue));
    }

    pub fn failure(&mut self, kind: Kind, message: &str) {
        self.push(Issue {
            scene: self.scene.clone(),
            kind,
            entity: None,
            reference: String::new(),
            source: None,
            line: None,
            message: message.into(),
        });
    }

    /// 步号从 1 起算，启动时为 0，步间重载沿用刚完成的步号。
    pub fn collect<T>(&mut self, session: &mut PlaySession, result: &Result<T, String>) {
        let mut recorded = false;
        for notice in session.runner.drain_script_notices() {
            recorded = true;
            self.script(&session.assets, notice);
        }
        for message in session.runner.drain_save_errors() {
            self.failure(Kind::Runtime, &message);
        }
        if !recorded {
            if let Err(err) = result {
                self.failure(Kind::Runtime, err);
            }
        }
    }

    fn script(&mut self, assets: &AssetPaths, notice: ScriptNotice) {
        let ScriptNotice {
            phase,
            entity,
            reference,
            source,
            line,
            message,
        } = notice;
        let source = source
            .or_else(|| assets.resolve(&reference).ok())
            .and_then(|file| {
                Some(
                    file.strip_prefix(assets.root())
                        .ok()?
                        .to_str()?
                        .replace('\\', "/"),
                )
            });
        let message = match phase {
            ScriptPhase::Reloaded if entity.is_some() => {
                "保留 state 与生命周期进度，不重复执行 start".to_string()
            }
            ScriptPhase::Reloaded => "已切换批回调，保留模块状态与成员".to_string(),
            ScriptPhase::ReloadFailed => format!("继续使用原脚本 · {message}"),
            _ => message,
        };
        self.push(Issue {
            scene: self.scene.clone(),
            kind: Kind::Script(phase),
            entity,
            reference,
            source,
            line,
            message,
        });
    }

    /// 只在进入场景时检查声明的外部引用。共享同一文件的实体只查一次磁盘。
    pub fn check_resources(&mut self, world: &World, assets: &AssetPaths) {
        let mut checked = HashMap::new();
        let mut check = |key, slot: Binding, path: &str| {
            if path.is_empty()
                || (slot == Binding::Model && xgc_render::builtin_models().any(|p| p == path))
            {
                return;
            }
            let Some(reason) = checked.entry((slot, path.to_owned())).or_insert_with(|| {
                let resolved = if slot.schema().uses_search_paths() {
                    assets.resolve(path)
                } else {
                    assets.resolve_direct(path)
                };
                match resolved {
                    Ok(file) if file.is_file() => None,
                    Ok(_) => Some("目标不是文件".to_string()),
                    Err(e) => Some(e.to_string()),
                }
            }) else {
                return;
            };
            self.push(Issue {
                scene: self.scene.clone(),
                kind: Kind::Missing(slot),
                entity: world.entity(key),
                reference: path.into(),
                source: None,
                line: None,
                message: format!("{} · {reason}。停止 Play 后可重新绑定", slot.qualified()),
            });
        };
        world.for_each::<MeshRenderer>(|k, v| check(k, Binding::Model, &v.model));
        world.for_each::<Material>(|k, v| check(k, Binding::Material, &v.asset));
        world.for_each::<AudioSource>(|k, v| check(k, Binding::Audio, &v.clip));
    }
}

impl EditorState {
    pub(crate) fn diagnostic_scene(&self) -> &str {
        if self.is_playing() {
            return &self.play_log.scene;
        }
        self.current_scene()
            .or_else(|| self.path()?.file_name()?.to_str())
            .unwrap_or("Untitled")
    }
}
