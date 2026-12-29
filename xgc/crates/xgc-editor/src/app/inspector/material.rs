//! 材质覆盖位和数值属于两个可分别还原的字段。合并显示，不合并历史或写入路径。
use super::{
    details, egui, field_menu, leaf_row, value_editor, Component, ComponentRow, EditorApp,
    FieldControls, FieldEdit, Value, MUTED,
};
use crate::FieldRow;
use xgc_base::EntityId;
use xgc_world::Material;

#[derive(Clone, Copy)]
enum Source {
    Asset,
    Model,
}

#[derive(Clone, Copy)]
pub(super) struct Inherited {
    source: Source,
    values: [f32; 2],
}

impl Inherited {
    fn asset(asset: &xgc_render::MaterialAsset) -> Self {
        Self {
            source: Source::Asset,
            values: [asset.metallic, asset.roughness],
        }
    }

    fn model(mesh: &xgc_render::Mesh) -> Self {
        Self {
            source: Source::Model,
            values: [mesh.metallic, mesh.roughness],
        }
    }
}

/// 首帧 Inspector 先于视口绘制。只缓存当前引用的一对因子，资源刷新和切换项目时丢弃。
pub(in crate::app) struct MaterialSnapshot {
    reference: String,
    model: Option<String>,
    inherited: Option<Inherited>,
}

impl EditorApp<'_> {
    pub(super) fn inherited_material(&mut self, entity: EntityId) -> Option<Inherited> {
        let reference = &self.state.material(entity)?.asset;
        let world = self.state.world();
        let model = world.primary_model(world.key(entity)?);
        // 先读视口实际使用的资产，包括已清洗的数值。未绑定或解析失败时回到模型。
        if let Some(view) = &self.viewport {
            if let Some(asset) = view.renderer.meshes().cached_material(reference) {
                return Some(Inherited::asset(asset));
            }
        }
        let snapshot = &mut self.material_snapshot;
        if !snapshot
            .as_ref()
            .is_some_and(|s| s.reference == *reference && s.model.as_deref() == model)
        {
            let mut inherited = if reference.is_empty() {
                None
            } else {
                let mut cache = xgc_render::MeshCache::with_assets(self.state.asset_paths());
                cache
                    .material(reference)
                    .ok()
                    .flatten()
                    .map(Inherited::asset)
            };
            // 没有 GPU 时只取内建几何。外部模型等视口加载，不在 UI 线程重复导入。
            if inherited.is_none() && self.viewport.is_none() {
                inherited = model
                    .and_then(xgc_render::builtin_mesh)
                    .as_ref()
                    .map(Inherited::model);
            }
            *snapshot = Some(MaterialSnapshot {
                reference: reference.clone(),
                model: model.map(str::to_owned),
                inherited,
            });
        }
        let fallback = snapshot.as_ref()?.inherited;
        if fallback.is_some_and(|s| matches!(s.source, Source::Asset)) || self.viewport.is_none() {
            return fallback;
        }
        let view = self.viewport.as_ref()?;
        let eye = (!self.state.is_playing()).then(|| self.orbit.view(view.size).1);
        view.renderer
            .resident_view_model(world, entity, eye)
            .map(Inherited::model)
    }
}

pub(super) struct Parameter<'a> {
    index: usize,
    label: &'static str,
    number: &'a FieldRow,
    flag: &'a FieldRow,
}

pub(super) fn parameters<'a>(
    component: &'a ComponentRow,
    query: &str,
    all: bool,
) -> Vec<Parameter<'a>> {
    if component.id != Material::ID.0 {
        return Vec::new();
    }
    let find = |name: &str| component.fields.iter().find(|f| f.schema.name == name);
    [("metallic", "Metallic"), ("roughness", "Roughness")]
        .into_iter()
        .enumerate()
        .filter_map(|(index, (name, label))| {
            let flag = find(&format!("{name}_override"))?;
            let number = find(name)?;
            (all || flag.schema.name.contains(query)
                || label.to_lowercase().contains(query)
                || "override".contains(query))
            .then_some(Parameter {
                index,
                label,
                number,
                flag,
            })
        })
        .collect()
}

impl Parameter<'_> {
    pub fn contains(&self, field: &FieldRow) -> bool {
        field.schema.name == self.flag.schema.name || field.schema.name == self.number.schema.name
    }

    pub fn draw(
        &self,
        ui: &mut egui::Ui,
        inherited: Option<Inherited>,
        controls: FieldControls<'_>,
    ) -> Option<FieldEdit> {
        let path = &self.number.schema.name;
        let flag = &self.flag.schema;
        let Value::Bool(enabled) = self.flag.value else {
            return None;
        };
        let number = FieldControls {
            editable: controls.editable && enabled && !self.number.schema.read_only,
            ..controls
        };
        let toggle = FieldControls {
            editable: controls.editable && !flag.read_only,
            ..controls
        };
        ui.push_id(path, |ui| {
            let mut edit = None;
            let mut row = leaf_row(ui);
            details::label(&mut row, self.label, path, &self.number.schema, number);
            let mut checked = enabled;
            let change = row.add_enabled(
                toggle.editable,
                egui::Checkbox::new(&mut checked, "Override"),
            );
            if change.changed() && toggle.editable {
                edit = Some(FieldEdit {
                    path: flag.name.clone(),
                    value: Value::Bool(checked),
                });
            }
            field_menu(change, flag, &flag.name, toggle);
            let source = if enabled {
                "Local"
            } else {
                inherited.map_or("", |base| match base.source {
                    Source::Asset => "Material",
                    Source::Model => "Model",
                })
            };
            let width = (row.available_width() - 58.).clamp(32., 58.);
            row.allocate_ui(egui::vec2(width, row.available_height()), |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
                ui.spacing_mut().interact_size.x = width;
                if number.editable {
                    if let Some(value) = value_editor(ui, &self.number.value, &self.number.schema) {
                        edit.get_or_insert(FieldEdit {
                            path: path.clone(),
                            value,
                        });
                    }
                } else {
                    let value = if enabled {
                        self.number.value.as_f32()
                    } else {
                        inherited.map(|base| base.values[self.index])
                    };
                    let text = value.map_or_else(|| "Unavailable".into(), |v| format!("{v:.2}"));
                    let res = ui.add_sized(ui.available_size(), egui::Label::new(text).truncate());
                    if let Some(v) = value {
                        res.on_hover_text(v.to_string());
                    }
                }
            });
            if !source.is_empty() {
                row.colored_label(MUTED, source);
            }
            details::show(
                ui,
                number,
                &self.number.schema,
                path,
                &self.number.value,
                (!enabled).then_some("Stored on entity"),
            );
            details::show(ui, toggle, flag, &flag.name, &self.flag.value, None);
            edit
        })
        .inner
    }
}
