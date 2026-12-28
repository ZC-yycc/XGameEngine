//! 工程文本目录。场景和 Lua 保存引用及参数，显示时再选择语言和当前绑定。
use crate::{AssetPaths, ReadPathError};
use serde::{de::Error, Deserialize, Deserializer};
use std::collections::{BTreeMap, BTreeSet};
use xgc_base::Language;

pub const CATALOG: &str = "locales.ron";
pub const PREFIX: &str = "loc://";

/// 每次渲染按本次会话借用，不把译文写入世界、快照或存档。
#[derive(Default)]
pub struct GameText {
    pub catalog: TextCatalog,
    pub language: Language,
    pub bindings: BTreeMap<String, String>,
}

impl GameText {
    pub fn display(&self, raw: &str) -> Result<String, String> {
        self.catalog.resolve(raw, self.language, &self.bindings)
    }
}

// RON 的普通 Map 会悄悄采用后写的值。词条和每种译文均须唯一。
struct Unique<T>(BTreeMap<String, T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Unique<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Map<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Map<T> {
            type Value = Unique<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("文本映射")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut out = BTreeMap::new();
                while let Some((k, v)) = map.next_entry::<String, T>()? {
                    if out.contains_key(&k) {
                        return Err(A::Error::custom(format!("重复声明 {k}")));
                    }
                    out.insert(k, v);
                }
                Ok(Unique(out))
            }
        }
        d.deserialize_map(Map(std::marker::PhantomData))
    }
}

#[derive(Default, Debug)]
pub struct TextCatalog {
    entries: BTreeMap<String, BTreeMap<String, Template>>,
}

#[derive(Debug)]
struct Template {
    source: String,
    fields: BTreeSet<String>,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '.' | '-'))
}

fn binding_name(token: &str) -> Option<&str> {
    token.strip_prefix("key:")
}

impl Template {
    fn parse(source: String) -> Result<Self, String> {
        if source.trim().is_empty() {
            return Err("译文为空".into());
        }
        let mut fields = BTreeSet::new();
        let mut body = source.as_str();
        while let Some((prefix, after)) = body.split_once('{') {
            let Some((name, after)) = after.split_once('}') else {
                return Err("占位符缺少右花括号".into());
            };
            let valid = match binding_name(name) {
                Some(key) => valid_name(key.strip_suffix(['+', '-']).unwrap_or(key)),
                None => valid_name(name),
            };
            if prefix.contains('}') || !valid {
                return Err(format!("无效的占位符 {{{name}}}"));
            }
            fields.insert(name.to_owned());
            body = after;
        }
        if body.contains('}') {
            return Err("多余的右花括号".into());
        }
        Ok(Self { source, fields })
    }

    fn format(
        &self,
        params: &BTreeMap<&str, &str>,
        keys: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        let mut result = String::with_capacity(self.source.len());
        let mut body = self.source.as_str();
        while let Some((prefix, rest)) = body.split_once('{') {
            let (field, rest) = rest.split_once('}').expect("载入时已检查占位符");
            result.push_str(prefix);
            let value = match binding_name(field) {
                Some(name) => keys.get(name).map(String::as_str),
                None => params.get(field).copied(),
            }
            .ok_or_else(|| format!("缺少 {{{field}}}"))?;
            result.push_str(value);
            body = rest;
        }
        if let Some(arg) = params.keys().find(|k| !self.fields.contains(**k)) {
            return Err(format!("多余参数 {arg}"));
        }
        result.push_str(body);
        Ok(result)
    }
}

impl TextCatalog {
    pub fn load(assets: &AssetPaths) -> Result<Self, String> {
        let file = match assets.resolve_direct(CATALOG) {
            Ok(file) => file,
            Err(ReadPathError::Missing { .. }) => return Ok(Self::default()),
            Err(err) => return Err(err.to_string()),
        };
        if std::fs::symlink_metadata(&file)
            .map_err(|err| format!("{CATALOG}：{err}"))?
            .is_symlink()
        {
            return Err(format!("{CATALOG} 不能是链接"));
        }
        let bytes = assets
            .read_file(&file)
            .map_err(|err| format!("{CATALOG}：{err}"))?;
        Self::parse(&bytes)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let raw: Unique<Unique<String>> =
            ron::de::from_bytes(bytes).map_err(|e| format!("{CATALOG}：{e}"))?;
        let mut entries = BTreeMap::new();
        let mut errors = Vec::new();
        for (id, mut translations) in raw.0 {
            if !valid_name(&id) {
                errors.push(format!("非法词条名 {id:?}"));
            }
            let mut row = BTreeMap::new();
            for language in Language::ALL {
                let code = language.code();
                let Some(text) = translations.0.remove(code) else {
                    errors.push(format!("{id} 缺少 {code} 译文"));
                    continue;
                };
                match Template::parse(text) {
                    Err(e) => errors.push(format!("{id} {code} {e}")),
                    Ok(template) => {
                        if let Some(base) = row.get(Language::default().code()) {
                            let base: &Template = base;
                            if base.fields != template.fields {
                                errors.push(format!(
                                    "{id} {code} 占位符 {:?} 与 {} {:?} 不一致",
                                    template.fields,
                                    Language::default().code(),
                                    base.fields
                                ));
                            }
                        }
                        row.insert(code.to_owned(), template);
                    }
                }
            }
            for code in translations.0.keys() {
                errors.push(format!("{id} 未知语言 {code}"));
            }
            entries.insert(id, row);
        }
        if !errors.is_empty() {
            return Err(format!("{CATALOG}：{}", errors.join("；")));
        }
        Ok(Self { entries })
    }

    pub fn translations(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.entries.iter().flat_map(|(name, row)| {
            row.iter().map(move |(lang, template)| {
                (name.as_str(), lang.as_str(), template.source.as_str())
            })
        })
    }

    pub fn requires_input(&self) -> bool {
        self.entries.values().any(|row| {
            row[Language::default().code()]
                .fields
                .iter()
                .any(|field| binding_name(field).is_some())
        })
    }

    pub fn missing_bindings(&self, keys: &BTreeMap<String, String>) -> Vec<String> {
        let mut errors = Vec::new();
        for (id, row) in &self.entries {
            for name in row[Language::default().code()]
                .fields
                .iter()
                .filter_map(|f| binding_name(f))
            {
                if !keys.contains_key(name) {
                    errors.push(format!("{id} 未定义的输入 {name}"));
                }
            }
        }
        errors
    }

    /// 参数按原值拼接，不递归解释文字中的大括号或引用。
    pub fn resolve(
        &self,
        raw: &str,
        language: Language,
        keys: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        let Some(reference) = raw.strip_prefix(PREFIX) else {
            return Ok(raw.to_owned());
        };
        let (id, query) = reference.split_once('?').unwrap_or((reference, ""));
        let row = self
            .entries
            .get(id)
            .ok_or_else(|| format!("{CATALOG} 未定义词条 {id}"))?;
        let mut params = BTreeMap::new();
        if !query.is_empty() {
            for pair in query.split('&') {
                let Some((name, value)) = pair.split_once('=') else {
                    return Err(format!("{id} 缺少参数值 {pair}"));
                };
                if !valid_name(name) || value.is_empty() || params.insert(name, value).is_some() {
                    return Err(format!("{id} 参数无效或重复 {name}"));
                }
            }
        }
        row[language.code()]
            .format(&params, keys)
            .map_err(|err| format!("{id} {err}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> String {
        let entries =
            Language::ALL.map(|l| format!(r#""{}":"{} {{key:Jump}} {{n}}""#, l.code(), l.code()));
        format!(r#"{{"hint":{{{}}}}}"#, entries.join(","))
    }

    #[test]
    fn localization_resolves_each_language_without_reinterpreting_arguments() {
        let catalog = TextCatalog::parse(catalog().as_bytes()).unwrap();
        let keys = BTreeMap::from([("Jump".to_owned(), "J".to_owned())]);
        for lang in Language::ALL {
            assert_eq!(
                catalog
                    .resolve("loc://hint?n={key:Jump}", lang, &keys)
                    .unwrap(),
                format!("{} J {{key:Jump}}", lang.code())
            );
            assert_eq!(catalog.resolve("42", lang, &keys).unwrap(), "42");
        }
        for bad in [
            "loc://hint",
            "loc://unknown",
            "loc://hint?n=2&n=3",
            "loc://hint?n=1&extra=1",
            "loc://hint?n",
        ] {
            assert!(
                catalog.resolve(bad, Language::default(), &keys).is_err(),
                "{bad}"
            );
        }
        assert_eq!(catalog.missing_bindings(&Default::default()).len(), 1);
    }

    #[test]
    fn localization_rejects_duplicate_or_malformed_entries() {
        for bad in [
            catalog().replace(r#""ru":"#, r#""ru":"x","ru":"#),
            catalog().replace("{n}", "{n"),
            catalog().replace("{n}", "{foo:bar}"),
            catalog().replace("{n}", "n}"),
            catalog().replace("zh-CN", "fr"),
        ] {
            assert!(TextCatalog::parse(bad.as_bytes()).is_err(), "{bad}");
        }
    }
}
