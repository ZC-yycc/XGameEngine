//! 试玩和玩家共用设置草稿及提交逻辑。玩家窗口无需编辑器框架。
use crate::{
    preferences::{key_label, Override, Target},
    Language, Preferences, ScriptedRunner,
};
use std::collections::BTreeMap;
use xgc_sim::{Binding, InputMap, KeyCode};
pub mod words;
use words::*;
#[cfg(feature = "editor-window")]
mod preview;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveChoice {
    Retry,
    Discard,
    CancelQuit,
}

#[derive(Default)]
pub struct SettingsMenu {
    original: Option<InputMap>,
    draft: Option<Draft>,
}

struct Draft {
    values: Preferences,
    #[cfg(feature = "editor-window")]
    listening: Option<Target>,
    failed: bool,
    #[cfg(feature = "editor-window")]
    keyboard: bool,
}

impl SettingsMenu {
    pub fn new(runner: &ScriptedRunner, input: &mut Option<InputMap>) -> Self {
        let menu = Self {
            original: input.clone(),
            draft: None,
        };
        if let Some(map) = input {
            runner.preferences().apply_bindings(map);
        }
        menu
    }

    pub fn open(&mut self, runner: &mut ScriptedRunner) {
        if self.draft.is_some() {
            return;
        }
        runner.clear_input();
        self.draft = Some(Draft {
            values: runner.preferences().clone(),
            #[cfg(feature = "editor-window")]
            listening: None,
            failed: false,
            #[cfg(feature = "editor-window")]
            keyboard: false,
        });
    }

    pub fn is_open(&self) -> bool {
        self.draft.is_some()
    }

    pub fn pending(&self, runner: &ScriptedRunner) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|d| d.failed || &d.values != runner.preferences())
    }

    pub fn values(&self) -> Option<&Preferences> {
        self.draft.as_ref().map(|d| &d.values)
    }

    pub fn edit(&mut self) -> Option<&mut Preferences> {
        self.draft.as_mut().map(|d| &mut d.values)
    }

    pub fn failed(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.failed)
    }

    pub fn cancel(&mut self) {
        self.draft = None;
    }

    pub fn apply(&mut self, runner: &mut ScriptedRunner, input: &mut Option<InputMap>) -> bool {
        let Some(draft) = &mut self.draft else {
            return false;
        };
        if let Err(err) = runner.save_preferences(draft.values.clone()) {
            eprintln!("写入 settings.json 失败：{err}");
            draft.failed = true;
            return false;
        }
        *input = self.original.clone();
        if let Some(map) = input {
            runner.preferences().apply_bindings(map);
            runner.refresh_text_bindings(map);
        }
        self.draft = None;
        true
    }

    pub fn has_bindings(&self) -> bool {
        self.original
            .as_ref()
            .is_some_and(|m| !m.actions.is_empty() || !m.axes.is_empty())
    }

    pub fn bindings(&self) -> Vec<BindingRow> {
        match (&self.draft, &self.original) {
            (Some(d), Some(m)) => d.binding_table(m, d.values.language).0,
            _ => Vec::new(),
        }
    }

    pub fn rebind(&mut self, row: usize, key: Option<KeyCode>) {
        if let Some(target) = self.bindings().get(row).map(|r| r.target.clone()) {
            if let Some(values) = self.edit() {
                values.bindings.retain(|b| b.target != target);
                if let Some(key) = key {
                    values.bindings.push(Override { target, key });
                }
            }
        }
    }

    pub fn reset_keys(&mut self) {
        if let Some(draft) = &mut self.draft {
            draft.values.bindings.clear();
        }
    }
}

pub struct BindingRow {
    target: Target,
    pub name: String,
    key: Option<KeyCode>,
    pub others: Vec<String>,
    pub shared: bool,
    pub changed: bool,
}

impl BindingRow {
    pub fn label(&self) -> String {
        self.key.map_or_else(|| "—".to_owned(), key_label)
    }
}

impl Draft {
    fn binding_table(
        &self,
        original: &InputMap,
        lang: Language,
    ) -> (Vec<BindingRow>, BTreeMap<KeyCode, Vec<usize>>) {
        let mut map = original.clone();
        self.values.apply_bindings(&mut map);
        let mut rows = Vec::new();
        // 一个动作的备用键仍能实际触发，不能只看主键，也不能与自身冲突。
        let mut users = std::collections::BTreeMap::new();
        let mut row = |target, name: String, bindings: &[Binding]| {
            let mut primary = None;
            let mut others = Vec::new();
            for binding in bindings {
                if let Binding::Key(code) = binding {
                    let indices = users.entry(*code).or_insert_with(Vec::new);
                    if indices.last() != Some(&rows.len()) {
                        indices.push(rows.len());
                    }
                    if primary.is_none() {
                        primary = Some(*code);
                        continue;
                    }
                }
                others.push(crate::preferences::binding_label(binding));
            }
            let changed = self.values.bindings.iter().any(|b| b.target == target);
            rows.push(BindingRow {
                target,
                name,
                key: primary,
                others,
                shared: false,
                changed,
            });
        };
        for (name, bindings) in &map.actions {
            row(
                Target::Action(name.clone()),
                control(lang, name).to_owned(),
                bindings,
            );
        }
        for (name, axis) in &map.axes {
            row(
                Target::Negative(name.clone()),
                format!("{}  −", control(lang, name)),
                &axis.negative,
            );
            row(
                Target::Positive(name.clone()),
                format!("{}  +", control(lang, name)),
                &axis.positive,
            );
        }
        for indices in users.values().filter(|indices| indices.len() > 1) {
            for &index in indices {
                rows[index].shared = true;
            }
        }
        (rows, users)
    }
}
