//! 还原用来源原文，身份和解码结果仅用于复核。每次明确操作只解码一次同一路径。
use super::{clips, identity, Binding, EditorState, Preview, ProjectPrefabs, SearchPaths};
use crate::prefab_ops::MemberSource;
use std::{collections::BTreeMap, path::Path};
use xgc_base::EntityId;
use xgc_world::{Command, Plan};

#[derive(PartialEq)]
pub(crate) struct Resources {
    pub slot: Binding,
    paths: BTreeMap<String, Option<String>>,
    checked: BTreeMap<String, (String, Preview)>,
}

impl Resources {
    pub fn path(&self, raw: &str) -> Option<&str> {
        self.paths.get(raw)?.as_deref()
    }

    pub fn read(
        state: &EditorState,
        project: Option<&ProjectPrefabs>,
        ids: &[EntityId],
        sources: &[MemberSource],
        slot: Binding,
        plan: &mut Plan,
    ) -> Result<Self, String> {
        let search = SearchPaths::new(if slot.schema().uses_search_paths() {
            state
                .project
                .as_ref()
                .map_or(&[][..], |p| p.manifest().search_paths.as_slice())
        } else {
            &[]
        });
        let mut result = Self {
            slot,
            paths: BTreeMap::new(),
            checked: BTreeMap::new(),
        };
        let changes = plan
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                Command::SetField { entity, value, .. } => Some((*entity, value)),
                _ => None,
            })
            .collect::<BTreeMap<_, _>>();
        let mut clips = Vec::new();
        for (&id, member) in ids.iter().zip(sources) {
            let raw = member
                .field
                .current
                .as_string()
                .ok_or("Expected a resource reference")?;
            let next = changes
                .get(&id)
                .map_or(Some(raw), |v| v.as_string())
                .ok_or("Invalid source reference")?;
            for key in [raw, next] {
                result
                    .paths
                    .entry(key.to_owned())
                    .or_insert_with(|| resolve(project, &search, key));
            }
            // 无效的旧值仍可修复。来源必须逐项有效，包括无需写入的成员。
            let duration = result.check(project, next).map_err(|reason| {
                format!("#{id}  {} source unavailable. {reason}", slot.label())
            })?;
            if slot == Binding::Clip && changes.contains_key(&id) {
                clips.extend(clips::commands(state, id, duration.map(|t| (next, t)))?);
            }
        }
        if slot == Binding::Clip {
            *plan = state.world().plan(clips);
            if !plan.is_valid() {
                return Err("Cannot restore all transform clips. Check each Animator.".into());
            }
        }
        Ok(result)
    }

    fn check(
        &mut self,
        project: Option<&ProjectPrefabs>,
        raw: &str,
    ) -> Result<Option<f32>, String> {
        if raw.is_empty() {
            return if matches!(self.slot, Binding::Script(_)) {
                Err("Missing script path.".into())
            } else {
                Ok(None)
            };
        }
        let path = self.paths[raw]
            .as_deref()
            .ok_or_else(|| format!("Check file and GUID for {raw}."))?;
        let entry = match self.checked.entry(path.to_owned()) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => {
                let (root, key) = if path.starts_with("builtin://") {
                    (Path::new(""), path.to_owned())
                } else {
                    let p = project.ok_or("Open the project first.")?;
                    let key = identity(p.root(), path, p.catalog())
                        .map_err(|_| format!("Check {path}.meta for a unique GUID."))?;
                    (p.root(), key)
                };
                let preview =
                    EditorState::read_preview(root, self.slot, path).map_err(|error| {
                        if self.slot == Binding::Model && path.starts_with("builtin://") {
                            format!("{error} Fix the source prefab and reopen the field.")
                        } else {
                            format!("Check {path} and its dependencies.")
                        }
                    })?;
                if preview.error().is_some() {
                    return Err(format!("Check the Lua syntax in {path}."));
                }
                e.insert((key, preview))
            }
        };
        if raw.starts_with("guid://") && entry.0 != raw {
            return Err(format!("Check GUID for {path}."));
        }
        Ok(match &entry.1 {
            Preview::Clip(data) => Some(data.duration),
            _ => None,
        })
    }
}

fn resolve(project: Option<&ProjectPrefabs>, search: &SearchPaths, raw: &str) -> Option<String> {
    if raw.starts_with("builtin://") {
        return Some(raw.into());
    }
    let p = project?;
    let path = xgc_asset::resolve_read_path(p.root(), raw, search, Some(p.catalog())).ok()?;
    Some(
        path.strip_prefix(p.root())
            .ok()?
            .to_str()?
            .replace('\\', "/"),
    )
}
