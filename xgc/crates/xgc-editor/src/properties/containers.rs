//! 容器的一次结构编辑只生成一个整值。叶子编辑继续使用反射路径，避免重写相邻条目。
use xgc_reflect::{FieldSchema, Value};

pub enum Structure<'a> {
    Append,
    RemoveIndex(usize),
    MoveIndex { from: usize, to: usize },
    Insert(&'a str),
    RemoveKey(&'a str),
    Switch(&'a str),
}

impl Structure<'_> {
    pub fn apply(self, schema: &FieldSchema, value: &Value) -> Option<Value> {
        if schema.read_only {
            return None;
        }
        let element = || schema.element.as_deref().map(|e| e.default.clone());
        match (self, value) {
            // 脚本挂载由资源选择器追加，不能把字符串默认值写成空脚本。
            (Self::Append, Value::List(items))
                if schema.element.as_deref()?.asset != Some(xgc_reflect::AssetKind::Script) =>
            {
                let mut next = items.clone();
                next.push(element()?);
                Some(Value::List(next))
            }
            (Self::RemoveIndex(index), Value::List(items)) if index < items.len() => {
                let mut next = items.clone();
                next.remove(index);
                Some(Value::List(next))
            }
            (Self::MoveIndex { from, to }, Value::List(items))
                if from < items.len() && to < items.len() && from != to =>
            {
                // to 是移动后的下标，跨行移动时中间条目的相对顺序不变。
                let mut next = items.clone();
                if from < to {
                    next[from..=to].rotate_left(1);
                } else {
                    next[to..=from].rotate_right(1);
                }
                Some(Value::List(next))
            }
            (Self::Insert(key), Value::Map(entries)) if !entries.contains_key(key) => {
                let mut next = entries.clone();
                next.insert(key.into(), element()?);
                Some(Value::Map(next))
            }
            (Self::RemoveKey(key), Value::Map(entries)) if entries.contains_key(key) => {
                let mut next = entries.clone();
                next.remove(key);
                Some(Value::Map(next))
            }
            (Self::Switch(name), Value::Enum { variant, .. }) if variant != name => {
                let branch = schema.variant(name)?;
                Some(Value::Enum {
                    variant: name.into(),
                    payload: Box::new(branch.default.clone()),
                })
            }
            _ => None,
        }
    }
}
