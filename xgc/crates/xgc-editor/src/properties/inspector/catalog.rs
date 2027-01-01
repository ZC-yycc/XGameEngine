//! 选择器保存本次看到的路径和引用，提交前按项目目录重新核对，不能把失效的 GUID 当路径。
use super::{EditorState, FieldSchema, Model};
use crate::resource_ops::{identity, Binding, Library};
use xgc_reflect::AssetKind;

#[derive(Default)]
pub(super) struct Assets {
    items: Vec<(AssetKind, String, String)>,
}
fn slot(kind: AssetKind) -> Option<Binding> {
    [
        Binding::Model,
        Binding::Material,
        Binding::Audio,
        Binding::Script(None),
    ]
    .into_iter()
    .find(|b| b.schema() == kind)
}
fn uses(field: &FieldSchema, kind: AssetKind) -> bool {
    field.asset == Some(kind)
        || field
            .fields
            .iter()
            .chain(&field.variants)
            .chain(field.element.as_deref())
            .any(|f| uses(f, kind))
}
impl Assets {
    pub fn for_model(m: &Model, s: Option<&EditorState>) -> Result<Self, String> {
        let kinds: Vec<_> = [
            AssetKind::Model,
            AssetKind::Material,
            AssetKind::Script,
            AssetKind::Audio,
            AssetKind::Image,
            AssetKind::Prefab,
        ]
        .into_iter()
        .filter(|&k| {
            m.rows
                .iter()
                .map(|r| &r.schema)
                .chain(m.methods.iter().flat_map(|op| &op.schema.parameters))
                .any(|schema| uses(schema, k))
        })
        .collect();
        if m.locked || kinds.is_empty() {
            return Ok(Self::default());
        }
        Self::load(s, &kinds)
    }

    fn load(state: Option<&EditorState>, kinds: &[AssetKind]) -> Result<Self, String> {
        let mut items = Vec::new();
        if let Some((s, root)) = state.and_then(|s| s.project_root().map(|r| (s, r))) {
            let (library, files) = s.resource_index()?;
            for &kind in kinds {
                if let Some(slot) = slot(kind) {
                    Self::collect(&mut items, &library, slot);
                } else {
                    let ty = if kind == AssetKind::Image {
                        crate::AssetKind::Texture
                    } else {
                        crate::AssetKind::Prefab
                    };
                    let catalog =
                        xgc_asset::scan(root).map_err(|_| "Refresh the project asset index.")?;
                    for entry in files.iter().filter(|e| e.kind == ty) {
                        if let Ok(reference) = identity(root, &entry.path, &catalog) {
                            items.push((kind, entry.path.clone(), reference))
                        }
                    }
                }
            }
        } else if kinds.contains(&AssetKind::Model) {
            for name in xgc_render::builtin_models() {
                items.push((AssetKind::Model, name.into(), name.into()))
            }
        }
        Ok(Self { items })
    }

    fn collect(items: &mut Vec<(AssetKind, String, String)>, library: &Library, slot: Binding) {
        for path in library.paths(slot) {
            if let Ok(reference) = library.reference(path) {
                items.push((slot.schema(), path.into(), reference.into()));
            }
        }
    }

    pub fn choices(&self, kind: AssetKind, raw: &str) -> Vec<String> {
        let mut options = vec![if raw.is_empty() {
            "Unassigned".into()
        } else {
            self.items
                .iter()
                .find(|(k, _, r)| *k == kind && r == raw)
                .map_or_else(|| raw.to_owned(), |(_, p, _)| p.clone())
        }];
        options.extend(
            self.items
                .iter()
                .filter(|(k, _, r)| *k == kind && r != raw)
                .map(|(_, p, _)| p.clone()),
        );
        options
    }

    pub fn select(
        &self,
        state: Option<&EditorState>,
        kind: AssetKind,
        raw: &str,
        index: usize,
    ) -> Result<String, String> {
        if index == 0 {
            return Ok(raw.to_owned());
        }
        let item = self
            .items
            .iter()
            .filter(|(k, _, r)| *k == kind && r != raw)
            .nth(index - 1)
            .ok_or("Choose a listed asset.")?;
        let fresh = Self::load(state, &[kind])?;
        if !fresh.items.contains(item) {
            return Err("Asset changed. Reopen the inspector.".into());
        }
        if let Some((s, slot)) = state.filter(|s| s.project_root().is_some()).zip(slot(kind)) {
            s.preview_resource(slot, &item.1)
                .map_err(|_| "Select a readable asset of the expected type.")?;
        }
        Ok(item.2.clone())
    }
}
