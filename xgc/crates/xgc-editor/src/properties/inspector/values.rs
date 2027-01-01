//! 仅用 FieldSchema 与当前值选择控件。根对象来源不参与分派。
use super::{
    containers, methods, numeric, Address, Assets, EditorState, FieldSchema, Intent, Value,
};
use xgc_ui::{Choice, NumberBox, TextBox, Toggle};

pub(super) enum Editor {
    Flag(Toggle),
    Float(NumberBox),
    Line(TextBox),
    Select(Choice),
}

fn axes(v: &Value) -> Option<&[f64]> {
    match v {
        Value::Vec2(a) => Some(a),
        Value::Vec3(a) => Some(a),
        Value::Vec4(a) | Value::Quat(a) => Some(a),
        _ => None,
    }
}
pub fn count(v: &Value) -> usize {
    axes(v).map_or(1, <[f64]>::len)
}

pub fn axis(field: &FieldSchema, n: usize) -> &'static str {
    if field.name.ends_with("color") || field.name.ends_with("tint") {
        ["R", "G", "B", "A"][n]
    } else {
        ["X", "Y", "Z", "W"][n]
    }
}
fn number(field: &FieldSchema, value: f64, vector: bool) -> NumberBox {
    let short = if vector && value == f64::from(value as f32) {
        (value as f32).to_string()
    } else {
        numeric::number(field, value)
    };
    let value = short.parse().unwrap_or(value);
    let min = field.min.unwrap_or(f64::MIN);
    let max = field.max.unwrap_or(f64::MAX);
    NumberBox {
        value,
        min,
        max,
        step: field.step.unwrap_or(0.01),
    }
}

// 单行控件无法包含实际换行。只在编辑含控制字符的值时显示带引号的字符串字面量。
pub(super) fn quoted(v: &Value) -> bool {
    matches!(v, Value::String(s) if s.chars().any(char::is_control))
}
fn literal(text: &str) -> String {
    let quoted = serde_json::to_string(text).expect("字符串可编码");
    let mut result = String::new();
    for c in quoted.chars() {
        if c.is_control() {
            result.push_str(&format!("\\u{:04x}", c as u32));
        } else {
            result.push(c)
        }
    }
    result
}

pub(super) fn editor(
    label: &str,
    field: &FieldSchema,
    v: &Value,
    i: usize,
    assets: &Assets,
) -> Result<Editor, String> {
    let choose = |items| Choice::new(label, items);
    Ok(match v {
        Value::Bool(b) => Editor::Flag(Toggle::new(label, *b)),
        Value::F64(n) => Editor::Float(number(field, *n, false)),
        Value::I64(n) => Editor::Line(TextBox::new(label, n.to_string())),
        Value::Entity(id) => Editor::Line(TextBox::new(label, id.to_string())),
        Value::String(s) => match field.asset {
            Some(kind) => Editor::Select(choose(assets.choices(kind, s))),
            None if quoted(v) => Editor::Line(TextBox::new(label, literal(s))),
            None => Editor::Line(TextBox::new(label, s)),
        },
        Value::Enum { variant, .. } => {
            let mut choice = choose(
                field
                    .variants
                    .iter()
                    .map(|v| methods::title(&v.name))
                    .collect(),
            );
            choice.index = field
                .variants
                .iter()
                .position(|s| s.name == *variant)
                .ok_or("Unknown variant.")? as u32;
            Editor::Select(choice)
        }
        _ => Editor::Float(number(
            field,
            axes(v).ok_or("Expand the nested property.")?[i],
            true,
        )),
    })
}

fn vector(v: &Value, i: usize, next: f64) -> Result<Value, String> {
    let mut result = v.clone();
    let slots: &mut [f64] = match &mut result {
        Value::Vec2(a) => a,
        Value::Vec3(a) => a,
        Value::Vec4(a) | Value::Quat(a) => a,
        _ => return Err("Choose a vector property.".into()),
    };
    slots[i] = next;
    Ok(result)
}

pub(super) fn change(
    at: &Address,
    f: &FieldSchema,
    v: &Value,
    intent: &Intent,
    assets: &Assets,
    state: Option<&EditorState>,
) -> Result<Value, String> {
    let invalid = "Enter a valid value for this field.";
    let next = match (intent, v) {
        (Intent::Press, Value::Bool(b)) => Value::Bool(!b),
        (Intent::Submit(s), Value::String(_)) if f.asset.is_none() => Value::String(if quoted(v) {
            serde_json::from_str::<String>(s).map_err(|_| "Enter a quoted JSON string.")?
        } else {
            s.clone()
        }),
        (Intent::Submit(s), Value::I64(_)) => {
            Value::I64(s.trim().parse().map_err(|_| "Enter a whole number.")?)
        }
        (Intent::Submit(s), Value::Entity(_)) => {
            Value::Entity(s.trim().parse().map_err(|_| "Enter an object ID.")?)
        }
        (Intent::Submit(s), Value::F64(_)) => Value::F64(s.trim().parse().map_err(|_| invalid)?),
        (Intent::Submit(s), _) => vector(v, at.axis, s.trim().parse().map_err(|_| invalid)?)?,
        (Intent::Step(n), _) => {
            if let Some(a) = axes(v) {
                let mut scalar = f.clone();
                scalar.ty = "f64".into();
                let Value::F64(x) = numeric::stepped(&scalar, &Value::F64(a[at.axis]), *n)? else {
                    unreachable!()
                };
                vector(v, at.axis, x)?
            } else {
                numeric::stepped(f, v, *n)?
            }
        }
        (Intent::Choose(index), Value::String(raw)) => {
            Value::String(assets.select(state, f.asset.ok_or(invalid)?, raw, *index)?)
        }
        (Intent::Choose(index), Value::Enum { variant, .. }) => {
            let name = &f.variants.get(*index).ok_or(invalid)?.name;
            if name == variant {
                return Ok(v.clone());
            }
            containers::Structure::Switch(name)
                .apply(f, v)
                .ok_or(invalid)?
        }
        _ => return Err(invalid.into()),
    };
    if let Value::I64(x) = next {
        if f.min.is_some_and(|min| i128::from(x) < min.ceil() as i128)
            || f.max.is_some_and(|max| i128::from(x) > max.floor() as i128)
        {
            return Err("Enter a whole number in the declared range.".into());
        }
    }
    if !next.is_finite() {
        return Err(invalid.into());
    }
    numeric::checked(f, next)
}
