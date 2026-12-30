//! 工程文本目录。场景和 Lua 保存引用及参数，显示时再选择语言和当前绑定。
use crate::{AssetPaths, ReadPathError};
use serde::{de::Error, Deserialize, Deserializer};
use std::collections::{BTreeMap, BTreeSet};
use xgc_base::Language;

pub const CATALOG: &str = "locales.ron";
pub const PREFIX: &str = "loc://";

/// 会话内的游戏文本显示比例。只作用于排版，不能改变布局树、输入命中框或场景中的原始字号。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u16)]
pub enum TextScale {
    #[default]
    Percent100 = 100,
    Percent125 = 125,
    Percent150 = 150,
    Percent175 = 175,
    Percent200 = 200,
}

impl TextScale {
    pub const ALL: [Self; 5] = [
        Self::Percent100,
        Self::Percent125,
        Self::Percent150,
        Self::Percent175,
        Self::Percent200,
    ];

    pub fn percent(self) -> u16 {
        self as u16
    }

    pub fn pixels(self, authored: f32) -> f32 {
        authored.max(1.) * (f32::from(self.percent()) / 100.)
    }
}

/// 每次渲染按本次会话借用，不把译文写入世界、快照或存档。
#[derive(Default)]
pub struct GameText {
    pub catalog: TextCatalog,
    pub language: Language,
    pub scale: TextScale,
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
        if assets.package_catalog().is_none()
            && std::fs::symlink_metadata(&file)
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
            let mut row: BTreeMap<String, Template> = BTreeMap::new();
            for language in Language::ALL {
                let code = language.code();
                let Some(text) = translations.0.remove(code) else {
                    continue;
                };
                match Template::parse(text) {
                    Err(e) => errors.push(format!("{id} {code} {e}")),
                    Ok(template) => {
                        if let Some((base_code, base)) = row.first_key_value() {
                            if base.fields != template.fields {
                                errors.push(format!(
                                    "{id} {code} 占位符 {:?} 与 {} {:?} 不一致",
                                    template.fields, base_code, base.fields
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
            if row.is_empty() {
                errors.push(format!("{id} 至少需要一条译文"));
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
            row.values()
                .flat_map(|entry| &entry.fields)
                .any(|field| binding_name(field).is_some())
        })
    }

    pub fn missing_bindings(&self, keys: &BTreeMap<String, String>) -> Vec<String> {
        let mut errors = Vec::new();
        for (id, row) in &self.entries {
            // 同一词条已有的译文参数相同，每个缺失键只报一次。
            for name in row
                .values()
                .next()
                .into_iter()
                .flat_map(|entry| &entry.fields)
                .filter_map(|f| binding_name(f))
            {
                if !keys.contains_key(name) {
                    errors.push(format!("{id} 未定义的输入 {name}"));
                }
            }
        }
        errors
    }

    /// 编辑器只列出作者实际填写的译文，避免把运行时回退误报为已翻译。
    pub fn has_translation(&self, raw: &str, language: Language) -> bool {
        let Some(reference) = raw.strip_prefix(PREFIX) else {
            return false;
        };
        let id = reference.split('?').next().unwrap_or_default();
        self.entries
            .get(id)
            .is_some_and(|row| row.contains_key(language.code()))
    }

    /// 参数按原值拼接。当前语言缺失时优先英语，其次取语言表中第一个已有的译文。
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
        row.get(language.code())
            .or_else(|| row.get(Language::English.code()))
            .or_else(|| Language::ALL.iter().find_map(|l| row.get(l.code())))
            .ok_or_else(|| format!("{id} 没有可用译文"))?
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
    fn partial_catalog_keeps_game_text_and_checks_the_actual_entries() {
        let c = TextCatalog::parse(
            r#"{
            "action":{"en":"Press {key:Use}", "ja":"{key:Use} を押す"},
            "town":{"ko":"마을"}
        }"#
            .as_bytes(),
        )
        .unwrap();
        assert_eq!(c.translations().count(), 3);
        assert!(c.requires_input());
        assert_eq!(c.missing_bindings(&BTreeMap::new()).len(), 1);
        let keys = BTreeMap::from([("Use".to_owned(), "J".to_owned())]);
        let read = |key, lang| c.resolve(key, lang, &keys).unwrap();
        assert_eq!(read("loc://action", Language::Russian), "Press J");
        assert_eq!(read("loc://action", Language::Japanese), "J を押す");
        assert_eq!(read("loc://town", Language::English), "마을");
        assert_eq!(
            read("游戏 École Русский", Language::English),
            "游戏 École Русский"
        );
        for bad in [r#"{"town":{}}"#, r#"{"town":{"ja":"{a}","ko":"{b}"}}"#] {
            assert!(TextCatalog::parse(bad.as_bytes()).is_err());
        }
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
