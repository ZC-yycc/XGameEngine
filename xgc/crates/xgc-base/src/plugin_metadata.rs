//! 原生行为的作者声明。构建工具与宿主读取相同字节，DLL 不提供第二份组件目录。

use std::collections::BTreeSet;

use serde::{de, Deserialize, Deserializer, Serialize};

use crate::plugin_abi::{
    HOOK_DESTROY, HOOK_START, HOOK_UPDATE, LOCAL_YXZ_DEGREES, MAX_FIELDS, MAX_STATE_BYTES,
    WORLD_POSITION,
};

/// 原生项目和可运行包共用的文件身份。声明不授予 DLL 执行权限。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativePluginDeclaration {
    pub metadata: String,
    pub library: String,
    pub metadata_sha256: String,
    pub library_sha256: String,
}

impl NativePluginDeclaration {
    pub fn paths(&self) -> [&str; 2] {
        [&self.metadata, &self.library]
    }
}

pub const MAX_PLUGIN_METADATA_BYTES: usize = 64 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginMetadata {
    format_version: u32,
    pub plugin_id: String,
    pub components: Vec<BehaviorComponent>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BehaviorComponent {
    pub id: u32,
    pub name: String,
    pub summary: String,
    pub fields: Vec<BehaviorField>,
    #[serde(default)]
    pub methods: Vec<NativeMethod>,
    pub behavior: Behavior,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeMethod {
    pub name: String,
    pub callback_id: u32,
    pub parameters: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BehaviorField {
    pub name: String,
    pub default: f32,
    pub range: Option<[f32; 2]>,
    pub step: Option<f32>,
    pub unit: Option<String>,
    pub doc: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Behavior {
    pub callback_id: u32,
    pub state_len: u32,
    pub hooks: Hooks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hook {
    Start,
    Update,
    Destroy,
}

impl Hook {
    pub const ALL: [Self; 3] = [Self::Start, Self::Update, Self::Destroy];

    pub fn number(self) -> u32 {
        match self {
            Self::Start => HOOK_START,
            Self::Update => HOOK_UPDATE,
            Self::Destroy => HOOK_DESTROY,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hooks {
    start: Option<Access>,
    update: Option<Access>,
    destroy: Option<Access>,
}

impl Hooks {
    pub fn get(&self, hook: Hook) -> Option<Access> {
        match hook {
            Hook::Start => self.start,
            Hook::Update => self.update,
            Hook::Destroy => self.destroy,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Access {
    #[serde(deserialize_with = "transform_mask")]
    pub reads: u32,
    #[serde(deserialize_with = "transform_mask")]
    pub writes: u32,
}

fn transform_mask<'de, D: Deserializer<'de>>(de: D) -> Result<u32, D::Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Transform {
        LocalYxzDegrees,
        WorldPosition,
    }

    let mut mask = 0;
    for transform in Vec::<Transform>::deserialize(de)? {
        let flag = match transform {
            Transform::LocalYxzDegrees => LOCAL_YXZ_DEGREES,
            Transform::WorldPosition => WORLD_POSITION,
        };
        if mask & flag != 0 {
            return Err(de::Error::custom("变换权限重复"));
        }
        mask |= flag;
    }
    Ok(mask)
}

pub fn parse_plugin_metadata(bytes: &[u8]) -> Result<PluginMetadata, String> {
    if bytes.len() > MAX_PLUGIN_METADATA_BYTES {
        return Err("插件描述文件超出 64 KiB".into());
    }
    let metadata: PluginMetadata = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if metadata.format_version != 1
        || metadata.plugin_id.is_empty()
        || !metadata.plugin_id.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_.".contains(&byte)
        })
        || metadata.components.is_empty()
    {
        return Err("插件描述版本、名称或空组件列表不合法".into());
    }
    let mut callbacks = BTreeSet::new();
    for component in &metadata.components {
        let mut names = BTreeSet::new();
        let identifier = |s: &str| {
            s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        };
        for method in &component.methods {
            let mut parameters = BTreeSet::new();
            if !identifier(&method.name)
                || !names.insert(&method.name)
                || method.callback_id == 0
                || !callbacks.insert(method.callback_id)
                || component.fields.len() + method.parameters.len() > MAX_FIELDS
                || method
                    .parameters
                    .iter()
                    .any(|p| !identifier(p) || !parameters.insert(p))
            {
                return Err(format!(
                    "{} 的原生方法声明无效：{}",
                    component.name, method.name
                ));
            }
        }
        let behavior = &component.behavior;
        if !callbacks.insert(behavior.callback_id)
            || behavior.callback_id == 0
            || component.fields.len() > MAX_FIELDS
            || behavior.state_len as usize > MAX_STATE_BYTES
            || Hook::ALL
                .iter()
                .all(|hook| behavior.hooks.get(*hook).is_none())
        {
            return Err(format!(
                "{} 的行为编号、字段数、状态长度或钩子不合法",
                component.name
            ));
        }
        // 卸载时同一个持久 ID 可能已挂载新组件，旧回调不能写进新实例或新场景。
        if behavior
            .hooks
            .get(Hook::Destroy)
            .is_some_and(|access| access.writes != 0)
        {
            return Err(format!(
                "{} 的 destroy 钩子不能声明变换写入",
                component.name
            ));
        }
    }
    Ok(metadata)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"{
        "format_version":1,"plugin_id":"plugin-one","components":[{
            "id":2147483649,"name":"plugin.one","summary":"a","fields":[],"behavior":{
                "callback_id":1,"state_len":0,"hooks":{
                    "update":{"reads":["world_position"],"writes":[]}
                }
            }
        }]
    }"#;

    #[test]
    fn native_method_signatures_share_the_callback_namespace() {
        let valid=VALID.replace(r#""fields":[]"#,r#""fields":[],"methods":[{"name":"distance","callback_id":7,"parameters":["seconds"]}]"#);
        assert!(parse_plugin_metadata(valid.as_bytes()).is_ok());
        for invalid in [
            valid.replace(":7", ":1"),
            valid.replace("distance", ""),
            valid.replace("\"seconds\"", "\"x\",\"x\""),
        ] {
            assert!(parse_plugin_metadata(invalid.as_bytes()).is_err());
        }
    }

    #[test]
    fn metadata_has_one_strict_ordered_hook_declaration() {
        let metadata = parse_plugin_metadata(VALID.as_bytes()).unwrap();
        let hooks = &metadata.components[0].behavior.hooks;
        assert!(hooks.get(Hook::Start).is_none());
        let access = hooks.get(Hook::Update).unwrap();
        assert_eq!((access.reads, access.writes), (WORLD_POSITION, 0));
        for input in [
            VALID.replace("\"update\":", "\"update\":null,\"update\":"),
            VALID.replace(
                "\"world_position\"",
                "\"world_position\",\"world_position\"",
            ),
            VALID.replace("\"state_len\":0", "\"state_len\":65"),
            VALID.replace("\"format_version\":1", "\"format_version\":2"),
            VALID.replace("\"reads\":", "\"undeclared\":0,\"reads\":"),
            VALID
                .replace("\"update\"", "\"destroy\"")
                .replace("\"writes\":[]", "\"writes\":[\"world_position\"]"),
        ] {
            assert!(parse_plugin_metadata(input.as_bytes()).is_err(), "{input}");
        }
        assert!(parse_plugin_metadata(&vec![b' '; MAX_PLUGIN_METADATA_BYTES + 1]).is_err());
    }
}
