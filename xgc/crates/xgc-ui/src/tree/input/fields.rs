//! 控件的默认动作只写控件自身。场景更改由应用收到提交意图后决定。
use super::{body, Action, Hit, Key, NamedKey, Part, Role, Stroke, WidgetId, WidgetTree};
use crate::{NumberBox, TextBox, Toggle, TreeRow};
use xgc_reflect::{FieldPath, Value};

impl WidgetTree {
    pub(super) fn activate(&mut self, hit: Hit, double: bool) {
        if let Part::MenuItem(i) = hit.part {
            self.choose(hit.widget, i);
            return;
        }
        if self.send(hit, Action::Activate { double }) || hit.part != Part::Body {
            return;
        }
        let id = hit.widget;
        if let Some(v) = self.get::<Toggle>(id) {
            self.control_value(id, "toggle.checked", Value::Bool(!v.checked));
        } else if let Some(row) = self.get::<TreeRow>(id) {
            if row.branch {
                self.expand(id, !row.expanded);
            }
        } else if self.get::<crate::Choice>(id).is_some() {
            self.toggle_menu(id);
        } else if self.draft().is_none() {
            self.start_field(id);
        }
    }

    pub(super) fn control_value(&mut self, id: WidgetId, path: &str, v: Value) {
        // 内建动作只在匹配的类型上执行，值由已经校验过的控件实例导出。
        self.write(id, &FieldPath::parse(path).unwrap(), v)
            .expect("内建控件动作与属性不符");
    }
    fn expand(&mut self, id: WidgetId, value: bool) {
        self.control_value(id, "row.expanded", Value::Bool(value));
    }

    fn start_field(&mut self, id: WidgetId) -> bool {
        if self.role(id) != Some(Role::Text) {
            return false;
        }
        let value = if let Some(field) = self.get::<TextBox>(id) {
            field.value.clone()
        } else if let Some(field) = self.get::<NumberBox>(id) {
            field.value.to_string()
        } else {
            return false;
        };
        self.begin_edit(id, value).is_ok()
    }

    pub(super) fn field_key(&mut self, id: WidgetId, stroke: &Stroke) -> bool {
        use NamedKey::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Enter};
        let plain = stroke.modifiers.is_empty();
        if plain
            && matches!(stroke.key, Key::Named(ArrowLeft | ArrowRight))
            && self.get::<TreeRow>(id).is_some_and(|r| r.branch)
        {
            self.expand(id, stroke.key == Key::Named(ArrowRight));
            return true;
        }
        if self.role(id) != Some(Role::Text) {
            return false;
        }
        if plain
            && self.get::<NumberBox>(id).is_some()
            && matches!(stroke.key, Key::Named(ArrowUp | ArrowDown))
        {
            let action = if stroke.key == Key::Named(ArrowUp) {
                "increment"
            } else {
                "decrement"
            };
            // 边界上拒绝整步，验证失败时反射调用不会改写原值。
            if self.invoke(id, action, &[]).is_ok() {
                self.send(body(id), Action::Edited);
            }
            return true;
        }
        if plain && stroke.key == Key::Named(Enter) {
            return !stroke.repeat && self.start_field(id);
        }
        false
    }
    pub(super) fn update_field(&mut self, id: WidgetId, text: &str) -> Result<(), String> {
        if let Some(n) = self.get::<NumberBox>(id) {
            let value = text
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite() && (n.min..=n.max).contains(x))
                .ok_or_else(|| format!("Enter a number from {} to {}.", n.min, n.max))?;
            self.write(
                id,
                &FieldPath::parse("number.value").unwrap(),
                Value::F64(value),
            )?;
        } else if self.get::<TextBox>(id).is_some() {
            self.write(
                id,
                &FieldPath::parse("text.value").unwrap(),
                Value::String(text.to_owned()),
            )?;
        }
        Ok(())
    }

    pub(super) fn type_to_edit(&mut self, id: WidgetId, stroke: &Stroke) -> bool {
        !stroke.modifiers.super_key()
            && (!stroke.modifiers.control_key() || stroke.modifiers.alt_key())
            && stroke
                .text
                .as_ref()
                .is_some_and(|s| !s.is_empty() && !s.chars().any(char::is_control))
            && self.start_field(id)
    }
}
