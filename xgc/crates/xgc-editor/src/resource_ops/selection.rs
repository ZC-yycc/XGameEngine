//! 文件浏览、写入目标和提交共用一份选择状态。刷新文件目录不能重定向已经打开的字段。
use super::{
    AssetEntry, AssetKind, Binding, EditorState, EntityId, Library, Preview, References, Script,
};
use crate::{
    assets_ops::browser::{Browser, Source},
    authoring::ObjectDraft,
    WorldSource,
};
use std::sync::Arc;

pub mod create;
pub mod model;
mod picker;
pub mod reader;
mod references;
pub(crate) use references::Trail;
pub use references::{Group, Visit};

/// 实体修订可能因撤销回退，重开后也可能有完全相同的编号、值和修订。
pub struct FieldTarget {
    world: WorldSource,
    pub(crate) entity: EntityId,
    pub(crate) slot: Binding,
    revision: Option<u64>,
    raw: Option<String>,
    mounts: Option<Vec<String>>,
}

impl FieldTarget {
    pub fn capture(state: &EditorState, slot: Binding, entity: EntityId) -> Self {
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
            world: WorldSource::capture(state),
            entity,
            slot,
            revision: world.entity_revision(entity),
            raw: slot.current(state, entity).map(str::to_owned),
            mounts,
        }
    }

    pub fn current(&self, state: &EditorState) -> bool {
        let world = state.world();
        self.world.current(state)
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

    pub fn clear(&self, state: &mut EditorState) -> Result<(), String> {
        self.check(state)?;
        if self.slot == Binding::Script(None) {
            return Err("Select a script to remove".into());
        }
        state.asset_project()?;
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
pub struct Candidate {
    path: String,
    identity: Result<String, String>,
    preview: Result<Preview, String>,
    model: Option<Box<model::Session>>,
}

impl Candidate {
    pub(crate) fn read(
        state: &EditorState,
        library: &Library,
        slot: Binding,
        path: String,
    ) -> Self {
        let preview = state.preview_resource(slot, &path);
        let model = matches!(&preview, Ok(Preview::Model(_))).then(Box::default);
        Self {
            identity: library.reference(&path).map(str::to_owned),
            preview,
            model,
            path,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn identity(&self) -> Result<&str, &String> {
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

pub enum Target {
    References(Binding),
    Bind(FieldTarget),
    Create(ObjectDraft),
}

impl Target {
    pub fn entity(&self) -> Option<EntityId> {
        self.field().map(|b| b.entity)
    }
    pub fn field(&self) -> Option<&FieldTarget> {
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

/// 每次打开分配独立身份，迟到的操作不能应用到另一份预览。
#[derive(Clone)]
pub struct Picker(Arc<()>);

// 脚本槽同时只展示一个步骤。进入阅读或起草时保留列表的查询、候选与绑定目标。
enum ScriptPane {
    Preview,
    Reading(Box<reader::Session>),
    Creating(Box<create::Draft>),
}

impl ScriptPane {
    fn blocked(&self) -> Option<&'static str> {
        match self {
            Self::Preview => None,
            Self::Reading(_) => Some(reader::READ_ONLY),
            Self::Creating(_) => Some(create::BUSY),
        }
    }
}

pub struct Selection {
    owner: Picker,
    world: WorldSource,
    target: Target,
    candidate: Option<Candidate>,
    script: ScriptPane,
    query: String,
    report: References,
    group: Group,
    detail: Option<usize>,
    revision: u64,
}

pub enum Change {
    Created(EntityId),
    Bound(EntityId, Binding),
}

impl Selection {
    pub fn target(&self) -> &Target {
        &self.target
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn report(&self) -> &References {
        &self.report
    }

    pub fn slot(&self) -> Binding {
        self.target.slot()
    }

    pub fn stale(&self, state: &EditorState) -> bool {
        !matches!(self.target, Target::Create(_))
            && !state.is_playing()
            && self.revision != state.world().revision()
    }

    pub fn paths<'a>(&self, library: &'a Library) -> Vec<&'a str> {
        let query = self.query.trim().to_lowercase();
        library
            .paths(self.slot())
            .filter(|p| query.is_empty() || p.to_lowercase().contains(&query))
            .collect()
    }

    pub fn model_input(&self) -> Option<(&str, &str)> {
        let Target::Create(draft) = &self.target else {
            return None;
        };
        let hint = self
            .candidate
            .as_ref()
            .map(|c| crate::authoring::model_name(c.path()))
            .unwrap_or_default();
        Some((&draft.name, hint))
    }

    pub fn original(&self) -> Option<&str> {
        self.target.field()?.raw.as_deref()
    }

    pub fn candidate(&self) -> Option<&Candidate> {
        self.candidate.as_ref()
    }

    pub fn path(&self) -> Option<&str> {
        self.candidate().map(Candidate::path)
    }

    pub fn preview(&self) -> Option<&Result<Preview, String>> {
        self.candidate().map(|c| &c.preview)
    }

    fn refresh_report(&mut self, state: &EditorState, library: &Library, assets: &[AssetEntry]) {
        if !matches!(self.target, Target::Create(_)) {
            self.detail = None;
            self.report = state.scan_references(self.slot(), library, assets, true);
            self.revision = state.world().revision();
        }
    }

    pub fn blocked(&self, state: &EditorState) -> Option<String> {
        if let Some(reason) = self.script.blocked() {
            return Some(reason.into());
        }
        match &self.target {
            Target::References(_) => None,
            Target::Bind(field) => field.check(state).err(),
            Target::Create(draft) => draft.check(state).err().map(str::to_owned),
        }
    }

    pub fn ready(&self) -> bool {
        self.script.blocked().is_none()
            && self.candidate().is_some_and(|c| {
                c.identity.is_ok() && c.preview.as_ref().is_ok_and(|p| p.error().is_none())
            })
    }

    fn clear(&self, state: &mut EditorState) -> Result<Change, String> {
        let field = self.target.field().ok_or("Select a field to clear")?;
        field.clear(state)?;
        Ok(Change::Bound(field.entity, field.slot))
    }

    fn apply(&mut self, state: &mut EditorState, library: &Library) -> Result<Change, String> {
        let candidate = self.candidate.as_ref().ok_or("Choose a file first")?;
        match &mut self.target {
            Target::References(_) => Err("References are read-only".into()),
            Target::Create(draft) => draft
                .submit(state, Some((library, candidate)))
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
pub struct ReferenceClick {
    field: FieldTarget,
    edit: Arc<()>,
    picker: Option<Picker>,
    revision: u64,
    pub(crate) deadline: f64,
}

impl ReferenceClick {
    pub fn begin(state: &EditorState, entity: EntityId, slot: Binding, deadline: f64) -> Self {
        Self {
            field: FieldTarget::capture(state, slot, entity),
            edit: state.edit_context.clone(),
            picker: state.resource_selection().map(Selection::picker),
            revision: state.world().revision(),
            deadline,
        }
    }

    pub fn current(&self, state: &EditorState) -> bool {
        self.deadline.is_finite()
            && Arc::ptr_eq(&self.edit, &state.edit_context)
            && self.revision == state.world().revision()
            && self.field.check(state).is_ok()
            && match &self.picker {
                Some(picker) => picker.selection(state).is_ok(),
                None => state.resource_selection().is_none(),
            }
    }

    pub fn pairs(&self, state: &EditorState, entity: EntityId, slot: Binding, now: f64) -> bool {
        now.is_finite()
            && now <= self.deadline
            && self.field.entity == entity
            && self.field.slot == slot
            && self.current(state)
    }

    /// 第二次松开消费首次点击。定位只读原字段，不创建选择器或执行脚本。
    pub fn locate(
        self,
        state: &EditorState,
        browser: &mut Browser,
        entity: EntityId,
        slot: Binding,
        now: f64,
    ) -> Result<(), String> {
        if !self.pairs(state, entity, slot, now) {
            return Err("Select the resource field again.".into());
        }
        let reference = self
            .field
            .raw
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or("No file assigned to this field.")?;
        browser.reveal_source(state, Source::Field(slot, reference))
    }

    /// 截止时刻仍归双击。只有等待结束且首次点击仍属于该字段，才允许单击打开选择器。
    pub fn open(
        self,
        state: &mut EditorState,
        library: &Library,
        assets: &[AssetEntry],
        now: f64,
    ) -> Result<Picker, &'static str> {
        if !self.current(state) || !now.is_finite() || now <= self.deadline {
            return Err("Select the resource field again.");
        }
        let path = self.field.raw.clone();
        Picker::open(
            state,
            library,
            assets,
            Target::Bind(self.field),
            path.as_deref(),
        )
    }
}
