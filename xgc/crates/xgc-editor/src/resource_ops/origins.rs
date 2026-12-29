//! 反查显示本次读取的有效字段和定义它的层。只凭文件名或展开后碰巧相同的值，无法判定变体覆盖。
use super::*;
use xgc_store::{PrefabDefinition, PrefabOp, ResolvedPrefab};
use xgc_world::PrefabInstance;

pub(super) fn scene_source(components: &[ComponentData]) -> Option<(String, EntityId)> {
    let guid = field_value(components, PrefabInstance::ID, "source")?.as_string()?;
    let Value::Entity(id) = field_value(components, PrefabInstance::ID, "source_id")? else {
        return None;
    };
    Some((guid.into(), EntityId::from_raw(*id)))
}

#[derive(Default)]
pub(super) struct Origins {
    // 窗口索引只存当前组件字段，用户展开一行时才沿图遍历。相同挂载点的多份实例共用一条定义。
    files: BTreeMap<String, Layer>,
    paths: BTreeMap<String, String>,
}

#[derive(Default)]
struct Layer {
    variant: Option<String>,
    base: Option<String>,
    local: BTreeSet<EntityId>,
    mounts: BTreeMap<EntityId, (String, EntityId)>,
    overrides: BTreeMap<EntityId, Vec<String>>,
    fields: BTreeMap<EntityId, Option<Value>>,
}

impl Layer {
    fn field(&self, id: EntityId, slot: Binding) -> Option<&str> {
        let value = self.fields.get(&id)?.as_ref()?;
        match (value, slot) {
            (Value::List(items), Binding::Script(Some(i))) => items.get(i)?.as_string(),
            _ => value.as_string(),
        }
    }
    fn overrides(&self, id: EntityId, slot: Binding) -> bool {
        self.overrides.get(&id).is_some_and(|paths| {
            paths
                .iter()
                .any(|p| p == slot.field() || *p == slot.field_path())
        })
    }
}

impl Origins {
    pub(super) fn index(&mut self, path: &str, asset: &ResolvedPrefab, slot: Binding) {
        let mut layer = Layer {
            variant: asset.variant_source.clone(),
            ..Default::default()
        };
        // 变体结构只读与展开结果同批的原文，避免磁盘后来被替换而拼接两个版本。
        if layer.variant.is_some() {
            let Ok(PrefabDefinition::Variant {
                base,
                structure,
                overrides,
            }) = xgc_store::decode_prefab(&asset.layers[0].bytes)
            else {
                return;
            };
            layer.base = Some(base);
            for op in structure {
                match op {
                    PrefabOp::Mount { nested } => {
                        for (inner, outer) in nested.members {
                            layer.mounts.insert(outer, (nested.guid.clone(), inner));
                        }
                    }
                    PrefabOp::Add { entity } => {
                        layer.local.insert(entity.id);
                    }
                    PrefabOp::AddComponent {
                        source_id,
                        component,
                    } if component.component == slot.component() => {
                        layer.local.insert(source_id);
                    }
                    _ => {}
                }
            }
            for o in overrides
                .into_iter()
                .filter(|o| o.component == slot.component())
            {
                layer
                    .overrides
                    .entry(o.source_id)
                    .or_default()
                    .push(o.field_path);
            }
        }
        for e in &asset.world.entities {
            layer.fields.insert(
                e.id,
                field_value(&e.components, slot.component(), slot.field()).cloned(),
            );
        }
        self.files.insert(path.into(), layer);
    }
}

struct Link<'a> {
    edge: &'static str,
    path: &'a str,
    id: EntityId,
    value: Option<&'a str>,
    known: bool,
}

impl References {
    pub(super) fn resolve_sources(&mut self, reader: &ProjectPrefabs) {
        let mut names = BTreeSet::new();
        for row in self.by_path.values().flatten() {
            if let Some((name, _)) = &row.instance {
                names.insert(name);
            }
        }
        for file in self.origins.files.values() {
            if let Some(base) = &file.base {
                names.insert(base);
            }
            names.extend(file.mounts.values().map(|x| &x.0));
        }
        for name in names {
            if let Ok(path) = reader.source_path(name) {
                if let Ok(relative) = path.strip_prefix(reader.root()) {
                    self.origins
                        .paths
                        .insert(name.clone(), relative.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }

    fn link<'a>(
        &'a self,
        path: &'a str,
        id: EntityId,
        slot: Binding,
        instance: Option<&'a (String, EntityId)>,
    ) -> Option<Link<'a>> {
        let (edge, raw, id) = if let Some((source, member)) = instance {
            ("Instance", source, *member)
        } else {
            let doc = self.origins.files.get(path)?;
            if doc.local.contains(&id) {
                return None;
            }
            if let Some((guid, inner)) = doc.mounts.get(&id) {
                ("Mount", guid, *inner)
            } else {
                ("Base", doc.base.as_ref()?, id)
            }
        };
        let path = self.origins.paths.get(raw).unwrap_or(raw);
        let file = self
            .origins
            .files
            .get(path)
            .filter(|doc| doc.variant.as_ref().is_none_or(|guid| guid == raw));
        Some(Link {
            edge,
            path,
            id,
            value: file.and_then(|doc| doc.field(id, slot)),
            known: file.is_some_and(|doc| doc.fields.contains_key(&id)),
        })
    }

    pub(crate) fn relation(&self, row: &Usage) -> &'static str {
        if !row.prefab && row.instance.is_none() {
            return "Direct";
        }
        let link = self.link(&row.source, row.entity, row.slot, row.instance.as_ref());
        if link.as_ref().is_some_and(|l| !l.known) {
            return "Unknown";
        }
        if row.prefab
            && self
                .origins
                .files
                .get(&row.source)
                .is_some_and(|doc| doc.overrides(row.entity, row.slot))
        {
            return "Override";
        }
        match link {
            None => "Direct",
            Some(l) if l.value == Some(row.reference.as_str()) => "Inherited",
            Some(_) => "Override",
        }
    }

    pub(crate) fn chain<'a>(&'a self, row: &'a Usage) -> Vec<(String, &'a str)> {
        let mut result = Vec::new();
        if !row.prefab && row.instance.is_none() {
            return result;
        }
        let mut iter = self.link(&row.source, row.entity, row.slot, row.instance.as_ref());
        // 正常读取已拒绝循环。外部同时替换两份定义时，分别合法的快照也不能无限拼接。
        for _ in 0..=self.origins.files.len() {
            let Some(link) = iter else {
                break;
            };
            let label = format!("{}    {}    #{}", link.edge, link.path, link.id.raw());
            result.push((
                label,
                if link.known {
                    link.value.unwrap_or("No binding at this slot")
                } else {
                    "Source not available"
                },
            ));
            if !link.known {
                break;
            }
            iter = self.link(link.path, link.id, row.slot, None);
        }
        result
    }
}
