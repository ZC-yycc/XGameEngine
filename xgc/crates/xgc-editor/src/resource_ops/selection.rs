//! 文件浏览、写入目标和提交共用一份选择状态。刷新文件目录不能重定向已经打开的字段。
use super::{
    AssetEntry, AssetKind, Binding, EditorState, EntityId, Library, Preview, References, Script,
};
use crate::authoring::{ObjectDraft, SceneToken};

/// 实体修订可能因撤销回退，重开后也可能有完全相同的编号、值和修订。
pub(crate) struct FieldTarget {
    scene: SceneToken,
    pub(crate) entity: EntityId,
    pub(crate) slot: Binding,
    revision: Option<u64>,
    raw: Option<String>,
    mounts: Option<Vec<String>>,
}

impl FieldTarget {
    pub(crate) fn capture(state: &EditorState, slot: Binding, entity: EntityId) -> Self {
        let world = state.world();
        let mounts = if matches!(slot, Binding::Script(_)) {
            world
                .key(entity)
                .and_then(|key| world.get::<Script>(key))
                .map(|s| s.paths.clone())
        } else {
            None
        };
        Self {
            scene: state.scene_context.clone(),
            entity,
            slot,
            revision: world.entity_revision(entity),
            raw: slot.current(state, entity).map(str::to_owned),
            mounts,
        }
    }

    pub(crate) fn current(&self, state: &EditorState) -> bool {
        let world = state.world();
        self.scene.check(state).is_ok()
            && self.raw.is_some()
            && self.revision == world.entity_revision(self.entity)
            && self.raw.as_deref() == self.slot.current(state, self.entity)
            && self.mounts.as_ref().is_none_or(|paths| {
                world
                    .key(self.entity)
                    .and_then(|key| world.get::<Script>(key))
                    .is_some_and(|s| s.paths == *paths)
            })
    }

    fn check(&self, state: &EditorState) -> Result<(), String> {
        let id = self.entity;
        if state.is_playing() {
            return Err("Read-only during Play".into());
        }
        if !self.current(state) {
            return Err(format!(
                "Target #{id} changed. Reopen the field in Inspector."
            ));
        }
        if state.inspected() != Some(id)
            || (state.inspector_pin().is_none() && !state.group().is_empty())
        {
            return Err(format!("Select #{id} in Inspector to apply this change."));
        }
        Ok(())
    }

    pub(crate) fn clear(&self, state: &mut EditorState) -> Result<(), String> {
        self.check(state)?;
        if self.slot == Binding::Script(None) {
            return Err("Select a script to remove".into());
        }
        state.bind_resource(self.slot, self.entity, None)
    }

    pub(crate) fn drop_file(
        &self,
        state: &mut EditorState,
        library: &Library,
        path: &str,
    ) -> Result<(), String> {
        self.check(state)?;
        let slot = self.slot;
        if AssetKind::from_path(path) != slot.kind() {
            return Err(format!(
                "Entity #{}    {} accepts only {} {}",
                self.entity.raw(),
                slot.qualified(),
                slot.extensions(),
                slot.label()
            ));
        }
        let reference = state.validated_reference(slot, path, library.reference(path)?, None)?;
        state.bind_resource(slot, self.entity, Some((path, reference)))
    }
}

/// 一次预览固定路径、资源身份和解析结果。资源浏览器刷新索引不能代替用户重新预览。
pub(crate) struct Candidate {
    path: String,
    identity: Result<String, String>,
    preview: Result<Preview, String>,
}

impl Candidate {
    pub(crate) fn read(
        state: &EditorState,
        library: &Library,
        slot: Binding,
        path: String,
    ) -> Self {
        Self {
            identity: library.reference(&path).map(str::to_owned),
            preview: state.preview_resource(slot, &path),
            path,
        }
    }

    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    pub(crate) fn identity(&self) -> Result<&str, &String> {
        self.identity.as_deref()
    }

    pub(crate) fn verified(
        &self,
        state: &EditorState,
        library: &Library,
        slot: Binding,
    ) -> Result<String, String> {
        let expected = self.identity().map_err(Clone::clone)?;
        if library.reference(&self.path)? != expected {
            return Err(format!(
                "{} changed. Refresh and select it again.",
                slot.label()
            ));
        }
        let preview = self.preview.as_ref().map_err(Clone::clone)?;
        state.validated_reference(slot, &self.path, expected, Some(preview))
    }
}

pub(crate) enum Target {
    References(Binding),
    Bind(FieldTarget),
    Create(ObjectDraft),
}

impl Target {
    pub(crate) fn entity(&self) -> Option<EntityId> {
        self.field().map(|b| b.entity)
    }
    pub(crate) fn field(&self) -> Option<&FieldTarget> {
        if let Self::Bind(field) = self {
            Some(field)
        } else {
            None
        }
    }
    fn slot(&self) -> Binding {
        match self {
            Self::References(slot) => *slot,
            Self::Bind(field) => field.slot,
            Self::Create(_) => Binding::Model,
        }
    }
}

pub(crate) struct Selection {
    pub(crate) target: Target,
    candidate: Option<Candidate>,
    pub(crate) query: String,
    pub(crate) report: References,
    revision: u64,
    play_scene: Option<u64>,
}

pub(crate) enum Change {
    Created(EntityId),
    Bound(EntityId, Binding),
}

impl Selection {
    pub(crate) fn open(
        state: &EditorState,
        library: &Library,
        assets: &[AssetEntry],
        target: Target,
        path: Option<String>,
    ) -> Self {
        let mut selection = Self {
            target,
            candidate: None,
            query: String::new(),
            report: References::default(),
            revision: state.world().revision(),
            play_scene: state.play_scene_generation(),
        };
        selection.refresh_report(state, library, assets);
        if let Some(path) = path.filter(|p| library.resolve(selection.slot(), p).is_some()) {
            selection.choose(state, library, path);
        }
        selection
    }

    pub(crate) fn slot(&self) -> Binding {
        self.target.slot()
    }

    pub(crate) fn play_changed(&self, state: &EditorState) -> bool {
        self.play_scene != state.play_scene_generation()
    }

    pub(crate) fn stale(&self, state: &EditorState) -> bool {
        !matches!(self.target, Target::Create(_))
            && !state.is_playing()
            && self.revision != state.world().revision()
    }

    pub(crate) fn paths<'a>(&self, library: &'a Library) -> Vec<&'a str> {
        let query = self.query.trim().to_lowercase();
        library
            .paths(self.slot())
            .filter(|p| query.is_empty() || p.to_lowercase().contains(&query))
            .collect()
    }

    pub(crate) fn model_input(&mut self) -> Option<(&mut String, &str)> {
        let Target::Create(draft) = &mut self.target else {
            return None;
        };
        let hint = self
            .candidate
            .as_ref()
            .map(|c| crate::authoring::model_name(c.path()))
            .unwrap_or_default();
        Some((&mut draft.name, hint))
    }

    pub(crate) fn original(&self) -> Option<&str> {
        self.target.field()?.raw.as_deref()
    }

    pub(crate) fn candidate(&self) -> Option<&Candidate> {
        self.candidate.as_ref()
    }

    pub(crate) fn path(&self) -> Option<&str> {
        self.candidate().map(Candidate::path)
    }

    pub(crate) fn preview(&self) -> Option<&Result<Preview, String>> {
        self.candidate().map(|c| &c.preview)
    }

    pub(crate) fn choose(&mut self, state: &EditorState, library: &Library, path: String) {
        self.candidate = Some(Candidate::read(state, library, self.slot(), path));
    }

    pub(crate) fn find_broken(&mut self) {
        self.candidate = None;
    }

    fn refresh_report(&mut self, state: &EditorState, library: &Library, assets: &[AssetEntry]) {
        if !matches!(self.target, Target::Create(_)) {
            self.report = state.resource_references(self.slot(), library, assets);
            self.revision = state.world().revision();
        }
    }

    pub(crate) fn refresh(
        &mut self,
        state: &EditorState,
        library: &Library,
        assets: &[AssetEntry],
    ) {
        self.refresh_report(state, library, assets);
        if let Some(previous) = self.candidate.take() {
            self.choose(state, library, previous.path);
        }
    }

    pub(crate) fn blocked(&self, state: &EditorState) -> Option<String> {
        match &self.target {
            Target::References(_) => None,
            Target::Bind(field) => field.check(state).err(),
            Target::Create(draft) => draft.check(state).err(),
        }
    }

    pub(crate) fn ready(&self) -> bool {
        self.candidate().is_some_and(|c| {
            c.identity.is_ok() && c.preview.as_ref().is_ok_and(|p| p.error().is_none())
        })
    }

    pub(crate) fn clear(&self, state: &mut EditorState) -> Result<Change, String> {
        let field = self.target.field().ok_or("Select a field to clear")?;
        field.clear(state)?;
        Ok(Change::Bound(field.entity, field.slot))
    }

    pub(crate) fn apply(
        &self,
        state: &mut EditorState,
        library: &Library,
    ) -> Result<Change, String> {
        let candidate = self.candidate().ok_or("Choose a file first")?;
        match &self.target {
            Target::References(_) => Err("References are read-only".into()),
            Target::Create(draft) => draft
                .create_model(state, library, candidate)
                .map(Change::Created),
            Target::Bind(field) => {
                field.check(state)?;
                let reference = candidate.verified(state, library, field.slot)?;
                state.bind_resource(
                    field.slot,
                    field.entity,
                    Some((candidate.path(), reference)),
                )?;
                Ok(Change::Bound(field.entity, field.slot))
            }
        }
    }
}

/// 双击必须发生在同一世界、同一字段上。等待期间切换目标或场景就放弃首次点击。
pub(crate) struct ReferenceClick {
    pub(crate) field: FieldTarget,
    revision: u64,
    pub(crate) deadline: f64,
}

impl ReferenceClick {
    pub(crate) fn begin(
        state: &EditorState,
        entity: EntityId,
        slot: Binding,
        deadline: f64,
    ) -> Self {
        Self {
            field: FieldTarget::capture(state, slot, entity),
            revision: state.world().revision(),
            deadline,
        }
    }

    pub(crate) fn current(&self, state: &EditorState) -> bool {
        self.revision == state.world().revision() && self.field.check(state).is_ok()
    }

    pub(crate) fn pairs(
        &self,
        state: &EditorState,
        entity: EntityId,
        slot: Binding,
        now: f64,
    ) -> bool {
        now <= self.deadline
            && self.field.entity == entity
            && self.field.slot == slot
            && self.current(state)
    }
}
