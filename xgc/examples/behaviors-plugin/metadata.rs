//! 示例作者文件的解析在构建脚本和回放端只保留一份。

use serde::Deserialize;
use std::collections::BTreeMap;
use xgc_base::plugin_abi::{
    HOOK_DESTROY, HOOK_START, HOOK_UPDATE, LOCAL_YXZ_DEGREES, WORLD_POSITION,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plugin {
    pub format_version: u32,
    pub plugin_id: String,
    pub components: Vec<Component>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    pub id: u32,
    pub name: String,
    pub summary: String,
    pub fields: Vec<Field>,
    pub behavior: Behavior,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub name: String,
    pub default: f32,
    pub range: [f32; 2],
    pub step: f32,
    pub unit: String,
    pub doc: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Behavior {
    pub callback_id: u32,
    pub state_len: u32,
    pub hooks: BTreeMap<Hook, Access>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hook {
    Start,
    Update,
    Destroy,
}

impl Hook {
    pub fn number(self) -> u32 {
        match self {
            Self::Start => HOOK_START,
            Self::Update => HOOK_UPDATE,
            Self::Destroy => HOOK_DESTROY,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Access {
    reads: Vec<Transform>,
    writes: Vec<Transform>,
}

impl Access {
    pub fn masks(&self) -> (u32, u32) {
        (transform_mask(&self.reads), transform_mask(&self.writes))
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Transform {
    LocalYxzDegrees,
    WorldPosition,
}

fn transform_mask(transforms: &[Transform]) -> u32 {
    let mut mask = 0;
    for transform in transforms {
        let flag = match transform {
            Transform::LocalYxzDegrees => LOCAL_YXZ_DEGREES,
            Transform::WorldPosition => WORLD_POSITION,
        };
        assert_eq!(mask & flag, 0, "变换声明重复");
        mask |= flag;
    }
    mask
}
