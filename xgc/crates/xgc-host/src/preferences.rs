//! 用户设置只保存玩家覆盖项。工程更新增删动作时按名称套用，保留鼠标、模拟轴和备用键。
use crate::{Language, ScriptedRunner};
use serde::{Deserialize, Serialize};
use xgc_render::{QualityPreset, RenderQuality};
use xgc_sim::{Binding, BindingTarget, Combo, InputMap, KeyCode, PadButton};
use xgc_store::{DataScope, UserData};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Override<T> {
    pub target: BindingTarget,
    #[serde(flatten)]
    pub binding: T,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct ControllerButton {
    pub key: PadButton,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    version: u32,
    pub language: Language,
    pub volume: u8,
    pub quality: Option<QualityPreset>,
    pub(crate) bindings: Vec<Override<Combo>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) buttons: Vec<Override<ControllerButton>>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            version: 1,
            language: Language::default(),
            volume: 100,
            quality: None,
            bindings: Vec::new(),
            buttons: Vec::new(),
        }
    }
}

impl Preferences {
    fn validate(&self) -> Result<(), String> {
        if self.version != 1 || self.volume > 100 {
            return Err("设置版本或音量无效".into());
        }
        fn unique<T>(items: &[Override<T>]) -> bool {
            let mut seen = std::collections::HashSet::new();
            items.iter().all(|item| seen.insert(&item.target))
        }
        if !unique(&self.bindings) || !unique(&self.buttons) {
            return Err("同一输入重复改键".into());
        }
        Ok(())
    }

    fn read(data: &UserData) -> Result<Self, String> {
        // 自动化和输入回放以作者指定的输入与画质为基准，避免本机偏好改变证据。
        if data.scope() == DataScope::Automation {
            return Ok(Self::default());
        }
        let Some(bytes) = data.read_settings()? else {
            return Ok(Self::default());
        };
        let prefs: Self = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        prefs.validate()?;
        Ok(prefs)
    }

    /// 选择具体档位时替换工程画质的显式覆盖。恢复默认时完整使用工程配置。
    pub fn render_quality(&self, project: RenderQuality) -> RenderQuality {
        match self.quality {
            None => project,
            Some(preset) => RenderQuality {
                preset: Some(preset),
                ..Default::default()
            },
        }
    }

    pub fn apply_bindings(&self, map: &mut InputMap) {
        let mut apply = |target: &BindingTarget, next: Binding| {
            let Some(bindings) = target.bindings_mut(map) else {
                return;
            };
            if let Some(binding) = bindings.iter_mut().find(|b| {
                if next.is_keyboard() {
                    b.is_keyboard()
                } else {
                    matches!(b, Binding::Pad(_))
                }
            }) {
                *binding = next;
            } else {
                bindings.push(next);
            }
        };
        for item in &self.bindings {
            apply(&item.target, item.binding.clone().into());
        }
        for item in &self.buttons {
            apply(&item.target, Binding::Pad(item.binding.key));
        }
    }
}

impl ScriptedRunner {
    /// 工程与包在执行原生插件之前加载相同的词典，烘焙包只读经过清单核验的字节。
    pub fn load_game_text(&mut self, input: Option<&InputMap>) -> Result<(), String> {
        let catalog = xgc_asset::localization::TextCatalog::load(&self.assets)?;
        if let Some(map) = input {
            let mut active = map.clone();
            self.preferences.apply_bindings(&mut active);
            self.refresh_text_bindings(&active);
            let errors = catalog.missing_bindings(&self.game_text.bindings);
            if !errors.is_empty() {
                return Err(errors.join("；"));
            }
        }
        self.game_text.catalog = catalog;
        Ok(())
    }

    pub fn game_text(&self) -> &xgc_asset::localization::GameText {
        &self.game_text
    }

    pub(crate) fn refresh_text_bindings(&mut self, map: &InputMap) {
        self.game_text.bindings = binding_labels(map);
    }

    pub fn preferences(&self) -> &Preferences {
        &self.preferences
    }
    pub fn preferences_error(&self) -> Option<&str> {
        self.preferences_error.as_deref()
    }

    pub(crate) fn load_preferences(&mut self, data: &UserData) {
        self.preferences_error = None;
        self.preferences = Preferences::read(data).unwrap_or_else(|err| {
            let message = format!("读取 settings.json 失败，使用默认设置：{err}");
            eprintln!("{message}");
            self.preferences_error = Some(message);
            Preferences::default()
        });
        self.runtime.set_language(self.preferences.language);
        self.game_text.language = self.preferences.language;
    }

    /// 回放验证词条排版时只改自动化会话。脚本与绘制在第一步前取得同一种语言。
    pub fn set_replay_language(&mut self, language: Language) -> Result<(), String> {
        if !self
            .user_data
            .as_ref()
            .is_some_and(|data| data.scope() == DataScope::Automation)
        {
            return Err("回放语言仅用于自动化会话".into());
        }
        self.preferences.language = language;
        self.runtime.set_language(language);
        self.game_text.language = language;
        Ok(())
    }

    /// 只在写入成功后切换会话，磁盘失败允许在设置面板重试。
    pub fn save_preferences(&mut self, next: Preferences) -> Result<(), String> {
        let data = self.user_data.as_ref().ok_or("宿主未绑定用户目录")?;
        if data.scope() == DataScope::Automation {
            return Err("自动化不修改玩家设置".into());
        }
        next.validate()?;
        let bytes = serde_json::to_vec_pretty(&next).map_err(|err| err.to_string())?;
        data.write_settings(&bytes)?;
        self.runtime.set_language(next.language);
        self.game_text.language = next.language;
        self.preferences = next;
        self.preferences_error = None;
        self.clear_input();
        Ok(())
    }
}

/// 采用设置面板显示的主键。改为组合键时也要优先显示完整的主绑定。
pub fn binding_labels(map: &InputMap) -> std::collections::BTreeMap<String, String> {
    let mut result = std::collections::BTreeMap::new();
    let mut collect = |name: String, bindings: &[Binding]| {
        let first = bindings
            .iter()
            .find(|b| b.is_keyboard())
            .or_else(|| bindings.first());
        if let Some(binding) = first {
            result.insert(name, binding_label(binding));
        }
    };
    for (name, keys) in &map.actions {
        collect(name.clone(), keys);
    }
    for (name, axis) in &map.axes {
        collect(format!("{name}+"), &axis.positive);
        collect(format!("{name}-"), &axis.negative);
    }
    result
}

pub(crate) fn binding_label(binding: &Binding) -> String {
    match binding {
        Binding::Key(key) => key_label(*key),
        Binding::Pad(button) => format!("Pad {button:?}"),
        Binding::Analog(axis) => format!("Pad {axis:?}"),
        Binding::Mouse(button) => match button {
            xgc_sim::MouseButton::Left => "LMB",
            xgc_sim::MouseButton::Right => "RMB",
            xgc_sim::MouseButton::Middle => "MMB",
        }
        .to_owned(),
        Binding::Combo(combo) => {
            let mut keys = Vec::new();
            if combo.control {
                keys.push("Ctrl");
            }
            if combo.alt {
                keys.push("Alt");
            }
            if combo.shift {
                keys.push("Shift");
            }
            let main = key_label(combo.key);
            keys.push(&main);
            keys.join("+")
        }
    }
}

pub(crate) fn key_label(code: KeyCode) -> String {
    match code {
        KeyCode::ShiftLeft | KeyCode::ShiftRight => "Shift".into(),
        KeyCode::ControlLeft | KeyCode::ControlRight => "Ctrl".into(),
        KeyCode::AltLeft | KeyCode::AltRight => "Alt".into(),
        _ => {
            let name = format!("{code:?}");
            name.strip_prefix("Key")
                .or_else(|| name.strip_prefix("Digit"))
                .unwrap_or(&name)
                .to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xgc_sim::{InputState, MouseButton};

    #[test]
    fn remaps_preserve_unrelated_devices_and_axis_directions() {
        let mut map = InputMap::parse_ron(
            r#"InputMap(
            actions:{"Jump":[Key(Space),Mouse(Left),Key(KeyP)],"Use":[Mouse(Right)]},
            axes:{"Move":(positive:[Key(KeyD)],negative:[Key(KeyA)])})"#,
        )
        .unwrap();
        let mut settings = Preferences::default();
        for (target, key) in [
            (BindingTarget::Action("Jump".into()), KeyCode::KeyJ),
            (BindingTarget::Action("Use".into()), KeyCode::KeyE),
            (BindingTarget::Positive("Move".into()), KeyCode::ArrowRight),
            (BindingTarget::Action("Deleted".into()), KeyCode::KeyD),
        ] {
            settings.bindings.push(Override {
                target,
                binding: Combo {
                    key,
                    shift: false,
                    control: false,
                    alt: false,
                },
            })
        }
        settings.apply_bindings(&mut map);
        let mut input = InputState::default();
        input.keys.extend([KeyCode::KeyD, KeyCode::Space]);
        assert!(!map.action_down("Jump", &input));
        assert_eq!(map.axis_value("Move", &input), 0.);
        assert!(!map.actions.contains_key("Deleted"));
        input.keys = [KeyCode::KeyA].into();
        assert_eq!(map.axis_value("Move", &input), -1.);
        input.keys = [KeyCode::ArrowRight, KeyCode::KeyP, KeyCode::KeyE].into();
        assert_eq!(map.axis_value("Move", &input), 1.);
        assert!(map.action_down("Use", &input) && map.action_down("Jump", &input));
        input.keys.clear();
        input.mouse.extend([MouseButton::Left, MouseButton::Right]);
        assert!(map.action_down("Use", &input) && map.action_down("Jump", &input));
        settings.bindings.push(settings.bindings[0].clone());
        assert!(settings.validate().is_err());
    }
}
