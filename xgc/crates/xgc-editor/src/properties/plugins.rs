//! 组件来源按打开时的声明序号归组。文件检查只在打开详情和主动复核时进行。
use super::{components::Target, EditorState, EntityId, FieldSchema};
use crate::play_log::plugins::{startup, Denial};
use xgc_host::native::NativePluginTrust;
use xgc_reflect::{ComponentId, ComponentSchema};
use xgc_store::{NativePluginDeclaration, ProjectSession};

#[cfg(all(test, windows))]
mod tests;

pub(crate) struct PluginDetails {
    target: Target,
    pub(crate) origin: ComponentId,
    viewing: ComponentId,
    pub(crate) files: Result<(), String>,
    pub(crate) grant: Result<(), Denial>,
    pub(crate) show_reason: bool,
}

pub(crate) struct Source<'a> {
    project: &'a ProjectSession,
    index: usize,
    pub(crate) name: &'a str,
    pub(crate) declaration: &'a NativePluginDeclaration,
    pub(crate) schema: &'a ComponentSchema,
}

pub(crate) fn field_matches(field: &FieldSchema, query: &str) -> bool {
    field.doc.to_lowercase().contains(query)
        || field
            .unit
            .as_ref()
            .is_some_and(|unit| unit.to_lowercase().contains(query))
}

impl<'a> Source<'a> {
    pub(crate) fn find(state: &'a EditorState, id: u32) -> Option<Self> {
        let project = state.project.as_ref()?;
        let directory = project.project_components();
        let (index, name) = directory.plugin_source(ComponentId(id))?;
        Some(Self {
            project,
            index,
            name,
            declaration: project.manifest().native_plugins.get(index)?,
            schema: directory.registry().get(ComponentId(id))?,
        })
    }

    pub(crate) fn matches(&self, query: &str) -> bool {
        query == "plugin"
            || self.name.to_lowercase().contains(query)
            || self.schema.summary.to_lowercase().contains(query)
            || self
                .declaration
                .paths()
                .iter()
                .any(|path| path.to_lowercase().contains(query))
    }

    fn check_files(&self) -> Result<(), String> {
        crate::scene_ops::project::current_manifest(self.project)?;
        self.project
            .ensure_native_plugins_unchanged()
            .map_err(|e| crate::play_log::plugins::file_failure(self.project, &e.to_string()))
    }

    pub(crate) fn open(
        &self,
        state: &EditorState,
        entity: EntityId,
        trust: NativePluginTrust<'_>,
    ) -> Option<PluginDetails> {
        let origin = ComponentId(self.schema.id);
        let target = Target::capture(state, entity);
        if !target.current(state)
            || !std::ptr::eq(self.project, state.project.as_ref()?)
            || !state
                .world()
                .has_component(state.world().key(entity)?, origin)
        {
            return None;
        }
        Some(PluginDetails {
            target,
            origin,
            viewing: origin,
            files: self.check_files(),
            grant: startup(trust, &self.project.manifest().native_plugins),
            show_reason: false,
        })
    }

    pub(crate) fn schemas(&self) -> impl Iterator<Item = &'a ComponentSchema> + '_ {
        let directory = self.project.project_components();
        directory
            .registry()
            .f32_schemas()
            .filter(move |s| {
                directory
                    .plugin_source(ComponentId(s.id))
                    .is_some_and(|(index, _)| index == self.index)
            })
            .map(|s| s.as_ref())
    }
}

impl PluginDetails {
    pub(crate) fn source<'a>(&self, state: &'a EditorState) -> Option<Source<'a>> {
        let world = state.world();
        if !self.target.current(state)
            || !world.has_component(world.key(self.target.entity)?, self.origin)
        {
            return None;
        }
        Source::find(state, self.origin.0)
    }

    pub(crate) fn verify(&mut self, state: &EditorState) {
        if let Some(source) = self.source(state) {
            self.files = source.check_files();
        }
    }

    pub(crate) fn select(&mut self, state: &EditorState, id: ComponentId) {
        if self
            .source(state)
            .is_some_and(|s| s.schemas().any(|component| component.id == id.0))
        {
            self.viewing = id;
        }
    }

    pub(crate) fn viewing(&self) -> ComponentId {
        self.viewing
    }

    pub(crate) fn instances(&self, state: &EditorState) -> Vec<(EntityId, String)> {
        if self.source(state).is_none() {
            return vec![];
        }
        let world = state.world();
        let mut rows: Vec<_> = world
            .entity_keys()
            .filter(|(_, key)| world.has_component(*key, self.viewing))
            .map(|(entity, key)| (entity, state.entity_row(entity, key).name))
            .collect();
        rows.sort_unstable_by_key(|(entity, _)| *entity);
        rows
    }
}
