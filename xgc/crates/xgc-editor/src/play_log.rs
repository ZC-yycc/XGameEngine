//! 诊断只跟随当前工程，独立于 Play 世界、作者历史和磁盘文件。
pub mod filter;
pub mod plugins;
mod repair;
pub use repair::Repair;
pub mod source;
#[cfg(test)]
mod tests;
use crate::{resource_ops::Binding, EditorState, PlaySession};
use std::collections::{HashMap, HashSet, VecDeque};
use xgc_asset::AssetPaths;
use xgc_base::EntityId;
use xgc_host::{ScriptNotice, ScriptPhase};
use xgc_world::{AudioSource, Material, MeshRenderer, Script, World};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Plugin,
    Startup,
    Missing(Binding),
    Runtime,
    Script(ScriptPhase),
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Plugin => "Native plugin",
            Self::Startup => "Launch failed",
            Self::Missing(_) => "Missing asset",
            Self::Runtime | Self::Script(ScriptPhase::Hook(_)) => "Runtime error",
            Self::Script(ScriptPhase::Mount) => "Script load failed",
            Self::Script(ScriptPhase::ReloadFailed) => "Reload failed",
            Self::Script(ScriptPhase::Reloaded) => "Reloaded",
            Self::Script(ScriptPhase::Mounted | ScriptPhase::HookRecovered(_)) => "Recovered",
        }
    }

    pub fn error(self) -> bool {
        !matches!(
            self,
            Self::Script(
                ScriptPhase::Reloaded | ScriptPhase::Mounted | ScriptPhase::HookRecovered(_)
            )
        )
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ScriptEvent {
    pub slot: Option<usize>,
    pub active: Option<String>,
    pub attempted: Option<String>,
    pub line_text: Option<String>,
    pub recovered: Option<u64>,
    pub generation: u64,
}

impl ScriptEvent {
    pub fn target(&self) -> String {
        self.slot
            .map_or_else(|| "Batch".into(), |slot| format!("paths[{slot}]"))
    }

    pub fn versions(&self) -> String {
        let mut text = self.target();
        if let Some(active) = &self.active {
            text.push_str(&format!("\nActive   {active}"));
        }
        if let Some(attempted) = &self.attempted {
            text.push_str(&format!("\nAttempt   {attempted}"));
        }
        if let Some(line) = &self.line_text {
            text.push_str(&format!("\nRecorded line   {line}"));
        }
        if let Some(step) = self.recovered {
            text.push_str(&format!("\nRecovered at step {step}"));
        }
        text
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Issue {
    pub script: Option<Box<ScriptEvent>>,
    pub scene: String,
    pub kind: Kind,
    pub entity: Option<EntityId>,
    pub reference: String,
    pub source: Option<String>,
    pub line: Option<usize>,
    pub message: String,
}

impl Issue {
    pub fn same_scene(&self, state: &EditorState) -> bool {
        self.scene == state.diagnostic_scene()
            && self.script.as_ref().is_none_or(|script| {
                state
                    .play_scene_generation()
                    .is_none_or(|generation| generation == script.generation)
            })
    }

    /// 停止后字段可能已撤销、重排或删除，不能拿旧下标改现在的内容。
    pub fn binding(&self, state: &EditorState) -> Option<(EntityId, Binding)> {
        if !self.same_scene(state) {
            return None;
        }
        let id = self.entity?;
        let slot = match self.kind {
            Kind::Missing(slot) if slot.current(state, id) == Some(&self.reference) => slot,
            Kind::Script(_) => {
                let world = state.world();
                let script = world.get::<Script>(world.key(id)?)?;
                let slot = self.script.as_ref()?.slot?;
                if script.paths.get(slot)? != &self.reference {
                    return None;
                }
                Binding::Script(Some(slot))
            }
            _ => return None,
        };
        Some((id, slot))
    }
}

#[derive(Default)]
pub struct PlayLog {
    pub entries: VecDeque<(u64, Issue)>,
    // 切场读取由宿主在步末回调。失败不终止当前世界，在本步收集时归到发起请求的场景。
    pub(super) scene_errors: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    pub scene: String,
    pub step: u64,
    pub generation: u64,
    pub recent: Option<(u64, String)>,
}

// 编辑器翻译宿主的说明，保留 Lua 自身的调用栈和作者的错误原文。
fn script_message(reference: &str, message: String) -> String {
    if let Some((name, detail)) = message
        .strip_prefix("Lua 钩子 ")
        .and_then(|s| s.split_once(" 失败："))
    {
        return format!("Lua {name} failed   {detail}");
    }
    for (prefix, label) in [("脚本", "Lua"), ("批脚本", "Lua batch")] {
        if let Some(detail) = message.strip_prefix(&format!("{prefix} {reference} 执行失败："))
        {
            return format!("{label}   {detail}");
        }
    }
    message
}

impl PlayLog {
    pub fn feedback(&self, fallback: String) -> String {
        if let Some((step, issue)) = self.entries.back() {
            if *step == self.step && issue.kind == Kind::Plugin {
                return format!("Play blocked. {}   {}", issue.message, issue.reference);
            }
            if *step == self.step && issue.script.is_some() && issue.kind.error() {
                let message = issue.message.lines().next().unwrap_or_default();
                return format!("{}   {}   {message}", issue.kind.label(), issue.reference);
            }
        }
        fallback
    }

    pub fn observe(&mut self, world: &World) {
        // 同一个碰撞会为两边各发一条有向事件，显示时固定较小编号在前。
        if let Some(animation) = world.animation_events().last() {
            self.recent = Some((
                self.step,
                format!("{}   #{}", animation.name, animation.entity),
            ));
        } else if let Some(hit) = world.collision_events().last() {
            let kind = if hit.enter { "Enter" } else { "Exit" };
            self.recent = Some((
                self.step,
                format!(
                    "{kind} #{} + #{}",
                    hit.entity.min(hit.other),
                    hit.entity.max(hit.other)
                ),
            ));
        }
    }

    // 同一钩子连续报错仍是一个待处理来源。保留每条历史，清空时只留下最近的故障。
    fn pending_scripts(&self) -> impl Iterator<Item = usize> + '_ {
        let mut seen = HashSet::new();
        self.entries
            .iter()
            .enumerate()
            .rev()
            .filter_map(move |(index, (_, issue))| {
                let script = issue.script.as_ref()?;
                (issue.kind.error()
                    && script.recovered.is_none()
                    && script.generation == self.generation
                    && issue.scene == self.scene
                    && seen.insert((
                        issue.kind,
                        issue.entity,
                        script.slot,
                        &issue.reference,
                        &issue.source,
                    )))
                .then_some(index)
            })
    }

    pub fn error_count(&self) -> usize {
        self.pending_scripts().count()
            + self
                .entries
                .iter()
                .filter(|(_, issue)| issue.script.is_none() && issue.kind.error())
                .count()
    }

    pub fn clear_history(&mut self, playing: bool) {
        if playing {
            let mut pending = self.pending_scripts().collect::<Vec<_>>();
            let mut index = 0;
            self.entries.retain(|_| {
                let keep = pending.last() == Some(&index);
                if keep {
                    pending.pop();
                }
                index += 1;
                keep
            });
        } else {
            self.entries.clear();
        }
    }

    fn push(&mut self, issue: Issue) {
        if self.entries.len() == 256 {
            // 高频的重复错误不能挤掉另一项尚未恢复的重载提示。
            let mut pending = [false; 256];
            for index in self.pending_scripts() {
                pending[index] = true;
            }
            self.entries
                .remove(pending.iter().position(|keep| !keep).unwrap_or(0));
        }
        self.entries.push_back((self.step, issue));
    }

    pub fn failure(&mut self, kind: Kind, message: &str) {
        self.push(Issue {
            scene: self.scene.clone(),
            kind,
            script: None,
            entity: None,
            reference: String::new(),
            source: None,
            line: None,
            message: message.into(),
        });
    }

    /// 步号从 1 起算，启动时为 0，步间重载沿用刚完成的步号。
    pub(crate) fn collect<T>(&mut self, session: &mut PlaySession, result: &Result<T, String>) {
        let mut recorded = false;
        for notice in session.runner.drain_script_notices() {
            recorded |= Kind::Script(notice.phase).error();
            self.script(&session.assets, notice);
        }
        let scene_errors = self.scene_errors.take();
        for message in scene_errors {
            self.failure(Kind::Runtime, &message);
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
            slot,
            active,
            attempted,
            line_text,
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
        let message = script_message(&reference, message);
        let message = match phase {
            ScriptPhase::Reloaded if entity.is_some() => {
                "State and lifecycle retained. Start did not run again.".to_string()
            }
            ScriptPhase::Reloaded => {
                "Batch callbacks changed. Module state and members retained.".to_string()
            }
            ScriptPhase::ReloadFailed => format!("Previous script kept. {message}"),
            _ => message,
        };
        // 候选预检全部成功才会提交。另一场景、实体、重复引用槽或批模块不能替它解除告警。
        let resolved = match phase {
            ScriptPhase::Reloaded => Some(ScriptPhase::ReloadFailed),
            ScriptPhase::Mounted => Some(ScriptPhase::Mount),
            ScriptPhase::HookRecovered(hook) => Some(ScriptPhase::Hook(hook)),
            _ => None,
        };
        if let Some(failed) = resolved {
            for (_, previous) in &mut self.entries {
                if previous.kind == Kind::Script(failed)
                    && previous.entity == entity
                    && previous.reference == reference
                    && (failed == ScriptPhase::Mount || previous.source == source)
                    && previous.scene == self.scene
                {
                    if let Some(old) = &mut previous.script {
                        if old.generation == self.generation && old.slot == slot {
                            old.recovered.get_or_insert(self.step);
                        }
                    }
                }
            }
            if phase != ScriptPhase::Reloaded {
                return;
            }
        }
        self.push(Issue {
            scene: self.scene.clone(),
            script: Some(Box::new(ScriptEvent {
                slot,
                active,
                attempted,
                line_text,
                recovered: None,
                generation: self.generation,
            })),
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
                    Ok(_) => Some("Target is not a file".to_string()),
                    Err(e) => Some(e.to_string()),
                }
            }) else {
                return;
            };
            self.push(Issue {
                scene: self.scene.clone(),
                kind: Kind::Missing(slot),
                script: None,
                entity: world.entity(key),
                reference: path.into(),
                source: None,
                line: None,
                message: format!("{}   {reason}. Stop Play to rebind.", slot.qualified()),
            });
        };
        world.for_each::<MeshRenderer>(|k, v| check(k, Binding::Model, &v.model));
        world.for_each::<Material>(|k, v| check(k, Binding::Material, &v.asset));
        world.for_each::<AudioSource>(|k, v| check(k, Binding::Audio, &v.clip));
    }
}

impl EditorState {
    /// 暂停仍保留上次成功装载的版本。切场或挂载失效后不再提示旧世界的故障。
    pub fn running_previous_script(&self) -> Option<(&u64, &Issue, &ScriptEvent)> {
        self.play.as_ref()?;
        self.play_log
            .entries
            .iter()
            .rev()
            .find_map(|(step, issue)| {
                let script = issue.script.as_deref()?;
                (issue.kind == Kind::Script(ScriptPhase::ReloadFailed)
                    && script.recovered.is_none()
                    && issue.same_scene(self)
                    && (issue.entity.is_none() || issue.binding(self).is_some()))
                .then_some((step, issue, script))
            })
    }

    pub(crate) fn diagnostic_scene(&self) -> &str {
        if self.is_playing() {
            return &self.play_log.scene;
        }
        self.current_scene()
            .or_else(|| self.path()?.file_name()?.to_str())
            .unwrap_or("Untitled")
    }
}
