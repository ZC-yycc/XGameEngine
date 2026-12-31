//! 按反射叶字段的声明解释显式数值输入。显示和步进共用相同的十进制原值。
use xgc_reflect::{FieldSchema, Value};

/// 仅缩短从单精度无损扩展的值。内置字段的步长和范围也可能直接以双精度声明。
pub fn number(schema: &FieldSchema, value: f64) -> String {
    if schema.ty == "f32" && f64::from(value as f32) == value {
        (value as f32).to_string()
    } else {
        value.to_string()
    }
}

const INVALID: &str = "Invalid numeric value or range";

/// 与反射列使用同一个转换，比较和发命令时才能看到相同的目标值。
pub(super) fn checked(schema: &FieldSchema, value: Value) -> Result<Value, String> {
    match (schema.ty.as_str(), &value) {
        ("f32", _) => schema
            .decode_f32(&value)
            .map(|stored| Value::F64(f64::from(stored)))
            .map_err(|_| INVALID.into()),
        ("f64", Value::F64(v))
            if !v.is_finite()
                || schema.min.is_some_and(|min| *v < min)
                || schema.max.is_some_and(|max| *v > max) =>
        {
            Err(INVALID.into())
        }
        _ => Ok(value),
    }
}

// 只在显式步进时转换。直接相加会把 0.6f32 + 0.05f32 写成相邻值，
// 0.15 - 3 × 0.05 也会残留尾数。取两者中更多的小数位，保留不在步长网格上的原始偏移。
fn decimal_step(schema: &FieldSchema, current: f64, step: f64, steps: i32) -> Result<f64, String> {
    let current = number(schema, current);
    let step = number(schema, step);
    let places = |s: &str| s.split_once('.').map_or(0, |(_, part)| part.len());
    let precision = places(&current).max(places(&step));
    let parse = |s: &str| s.parse::<f64>().map_err(|_| INVALID);
    let result = parse(&current)? + parse(&step)? * f64::from(steps);
    if !result.is_finite() {
        return Err(INVALID.into());
    }
    let rounded = parse(&format!("{result:.precision$}"))?;
    Ok(if rounded == 0.0 { 0.0 } else { rounded })
}

pub(super) fn stepped(schema: &FieldSchema, current: &Value, steps: i32) -> Result<Value, String> {
    if steps == 0 {
        return Ok(current.clone());
    }
    let step = schema.step.unwrap_or(if matches!(current, Value::I64(_)) {
        1.0
    } else {
        0.01
    });
    if !step.is_finite() || step <= 0.0 {
        return Err(INVALID.into());
    }
    let (min, max) = match (schema.min, schema.max) {
        (Some(lo), Some(hi)) if lo.is_finite() && hi.is_finite() && lo <= hi => (lo, hi),
        (None, None) if schema.ty == "f32" => (f64::from(f32::MIN), f64::from(f32::MAX)),
        (None, None) => (f64::MIN, f64::MAX),
        _ => return Err(INVALID.into()),
    };
    let next = match (schema.ty.as_str(), current) {
        ("f32" | "f64", Value::F64(old)) if old.is_finite() => {
            let proposed = decimal_step(schema, *old, step, steps)?;
            Value::F64(proposed.clamp(min, max))
        }
        ("i64" | "u32", Value::I64(old)) if step.fract() == 0.0 && step <= i64::MAX as f64 => {
            // 整数不能途经浮点数，尤其是大于 2^53 的原值。
            let (lo, hi) = if schema.ty == "u32" {
                (0, i64::from(u32::MAX))
            } else {
                (i64::MIN, i64::MAX)
            };
            let lo = lo.max(min.ceil() as i64);
            let hi = hi.min(max.floor() as i64);
            if lo > hi {
                return Err(INVALID.into());
            }
            let proposed = i128::from(*old) + i128::from(steps) * (step as i128);
            Value::I64(proposed.clamp(i128::from(lo), i128::from(hi)) as i64)
        }
        _ => return Err("Select a numeric field".into()),
    };
    checked(schema, next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use xgc_reflect::{FieldDescriptor, FieldType};

    #[test]
    fn display_and_zero_steps_preserve_out_of_range_and_high_precision_values() {
        let schema = FieldSchema::from(
            FieldDescriptor::new("weight", FieldType::F64, Value::F64(0.0))
                .range(0., 1.)
                .step(0.05),
        );
        assert_eq!(number(&schema, 1.5), "1.5");
        assert_eq!(
            stepped(&schema, &Value::F64(1.5), 0).unwrap(),
            Value::F64(1.5)
        );
        assert_eq!(
            stepped(&schema, &Value::F64(0.02), -1).unwrap(),
            Value::F64(0.0)
        );
        assert!(checked(&schema, Value::F64(f64::NAN)).is_err());
        assert!(checked(&schema, Value::F64(1.5)).is_err());
        let high = f64::from(0.6_f32);
        assert_eq!(number(&schema, high), high.to_string());
        let mut single = schema.clone();
        single.ty = "f32".into();
        assert_eq!(number(&single, high), "0.6");
        assert_eq!(number(&single, 0.6000000001), "0.6000000001");
        for broken in [0., -1., f64::NAN, f64::INFINITY] {
            single.step = Some(broken);
            assert!(stepped(&single, &Value::F64(0.25), 1).is_err());
        }
        single.step = Some(0.1);
        single.min = Some(2.);
        assert!(stepped(&single, &Value::F64(0.25), 1).is_err());
    }

    #[test]
    fn decimal_steps_cross_zero_without_a_residual_or_losing_the_offset() {
        let single = FieldSchema::from(
            FieldDescriptor::new("offset", FieldType::F32, Value::F64(0.0))
                .step(f64::from(0.05_f32)),
        );
        let offset = |n: f32| Value::F64(f64::from(n));
        assert_eq!(stepped(&single, &offset(0.15), -3).unwrap(), offset(0.));
        assert_eq!(stepped(&single, &offset(0.157), -3).unwrap(), offset(0.007));
        let double = FieldSchema::from(
            FieldDescriptor::new("offset", FieldType::F64, Value::F64(0.0)).step(0.1),
        );
        assert_eq!(
            stepped(&double, &Value::F64(0.2), 1).unwrap(),
            Value::F64(0.3)
        );
        assert_eq!(
            stepped(&double, &Value::F64(1.0e-20), 1).unwrap(),
            Value::F64(0.1)
        );
    }

    #[test]
    fn integer_steps_preserve_large_values_and_stop_at_storage_limits() {
        let id = (1_i64 << 53) + 1;
        let signed = FieldSchema::from(FieldDescriptor::new(
            "counter",
            FieldType::I64,
            Value::I64(0),
        ));
        let step = |v, n| stepped(&signed, &Value::I64(v), n).unwrap();
        assert_eq!(step(id, 1), Value::I64(id + 1));
        assert_eq!(step(i64::MAX, 1), Value::I64(i64::MAX));
        assert_eq!(step(i64::MIN, -1), Value::I64(i64::MIN));
        let count = FieldSchema::from(
            FieldDescriptor::new("count", FieldType::U32, Value::I64(0))
                .range(0., 12.)
                .step(3.),
        );
        assert_eq!(stepped(&count, &Value::I64(1), -2).unwrap(), Value::I64(0));
        assert_eq!(stepped(&count, &Value::I64(11), 1).unwrap(), Value::I64(12));
    }
}
