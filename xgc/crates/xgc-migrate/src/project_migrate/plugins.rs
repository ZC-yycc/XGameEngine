//! 旧附件身份只用于定位迁移问题，不能充当 XGC 的组件类型 ID。

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer};
use xgc_world::{ComponentData, WorldData};

use crate::old_scene::{OldEntity, OldScene};
use crate::{migrate_parsed, MigrationError, MigrationReport, OldComponentData, PluginMigration};

pub(crate) fn project_standalone(
    scene: &OldScene,
) -> Result<(WorldData, MigrationReport), MigrationError> {
    let mut problems = Vec::new();
    let result = migrate_parsed(scene, &mut PluginProjection::new(None, None, &mut problems));
    if problems.is_empty() {
        result
    } else {
        Err(MigrationError::Parse(problems.join("\n")))
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub(crate) struct OldAttachmentIdentity {
    id: u64,
}

pub(crate) fn attachment_identity<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<OldAttachmentIdentity>, D::Error> {
    // 原格式写裸结构体；缺失由外层缺省处理，不要求旧 RON 写 Some。
    OldAttachmentIdentity::deserialize(deserializer).map(Some)
}

pub(crate) struct PluginProjection<'a> {
    mapping: Option<&'a PluginMigration>,
    source: Option<&'a str>,
    problems: &'a mut Vec<String>,
}

impl<'a> PluginProjection<'a> {
    pub(crate) fn new(
        mapping: Option<&'a PluginMigration>,
        source: Option<&'a str>,
        problems: &'a mut Vec<String>,
    ) -> Self {
        Self {
            mapping,
            source,
            problems,
        }
    }

    pub(crate) fn append(&mut self, entity: &OldEntity, output: &mut Vec<ComponentData>) -> usize {
        let before = output.len();
        let mut targets = BTreeMap::new();
        for entry in &entity.components.entries {
            let OldComponentData::Rust {
                registered_name,
                fields,
            } = &entry.data
            else {
                continue;
            };
            let result = match self.mapping {
                Some(mapping) => mapping.convert(registered_name, fields.as_ref()),
                None => Err("[MIGRATE.PLUGIN_MAPPING_MISSING] 缺少项目插件映射".into()),
            };
            let location = |identity: Option<OldAttachmentIdentity>, name: &str| {
                let source = self
                    .source
                    .map_or_else(String::new, |path| format!("{path} "));
                let attachment = identity.map_or_else(String::new, |id| format!(" 附件 {}", id.id));
                format!("{source}实体 {}{attachment} Rust {name:?}", entity.id.0)
            };
            match result {
                Ok(component) => match targets.entry(component.component) {
                    Entry::Vacant(target) => {
                        target.insert((entry.identity, registered_name));
                        output.push(component);
                    }
                    Entry::Occupied(target) => {
                        let (identity, name) = *target.get();
                        self.problems.push(format!(
                            "{}：[MIGRATE.PLUGIN_TARGET_DUPLICATE] 目标组件 {} 已由 {} 映射",
                            location(entry.identity, registered_name),
                            component.component,
                            location(identity, name),
                        ));
                    }
                },
                Err(message) => self.problems.push(format!(
                    "{}：{message}",
                    location(entry.identity, registered_name)
                )),
            }
        }
        output.len() - before
    }
}
