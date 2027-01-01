//! 选择器由编辑会话持有。隐藏控件时可以丢弃操作标识，重新显示时从同一份选择状态取回。
use super::{create, Candidate, Change, Library, Picker, ScriptPane, Selection, Target};
use crate::{authoring::ObjectDraft, AssetEntry, EditorState, WorldSource};
use std::sync::Arc;

const CLOSED: &str = "Resource selection changed. Reopen the picker.";

impl EditorState {
    pub fn resource_selection(&self) -> Option<&Selection> {
        self.resource_picker
            .as_deref()
            .filter(|s| s.world.current(self))
    }

    pub fn ensure_resources_ready(&self) -> Result<(), &'static str> {
        if self
            .resource_selection()
            .and_then(Selection::script_draft)
            .is_some_and(create::Draft::pending)
        {
            return Err(create::UNSAVED);
        }
        if self
            .resource_selection()
            .and_then(Selection::model_input)
            .is_some_and(|(name, _)| !name.is_empty())
        {
            return Err("Create or cancel the model draft first.");
        }
        Ok(())
    }

    /// 场景本身可能没有修改。替换或关闭会话前还要核对面板里未提交的输入。
    pub fn ensure_can_leave(&self) -> Result<(), &'static str> {
        self.ensure_name_ready()?;
        self.ensure_resources_ready()
    }
}

impl Selection {
    pub fn picker(&self) -> Picker {
        self.owner.clone()
    }
}

impl Picker {
    pub fn open(
        state: &mut EditorState,
        library: &Library,
        assets: &[AssetEntry],
        target: Target,
        path: Option<&str>,
    ) -> Result<Self, &'static str> {
        state.ensure_resources_ready()?;
        if state.is_playing() && !matches!(target, Target::References(_)) {
            return Err("Read-only during Play");
        }
        if target.field().is_some_and(|field| !field.current(state)) {
            return Err("Target changed. Reopen the field in Inspector.");
        }
        if let Target::Create(draft) = &target {
            draft.check(state)?;
        }
        let owner = Self(Arc::new(()));
        let mut selection = Selection {
            owner: owner.clone(),
            world: WorldSource::capture(state),
            target,
            candidate: None,
            script: ScriptPane::Preview,
            query: String::new(),
            report: Default::default(),
            group: Default::default(),
            detail: None,
            revision: state.world().revision(),
        };
        selection.refresh_report(state, library, assets);
        if let Some(actual) = path.and_then(|p| library.resolve(selection.slot(), p)) {
            selection.candidate = Some(Candidate::read(
                state,
                library,
                selection.slot(),
                actual.to_owned(),
            ));
        }
        state.reference_return = None;
        state.resource_picker = Some(Box::new(selection));
        Ok(owner)
    }

    pub fn model(
        state: &mut EditorState,
        library: &Library,
        path: Option<&str>,
    ) -> Result<Self, &'static str> {
        let target = Target::Create(ObjectDraft::begin(state));
        Self::open(state, library, &[], target, path.or(Some("builtin://cube")))
    }

    pub fn selection<'a>(&self, state: &'a EditorState) -> Result<&'a Selection, &'static str> {
        state
            .resource_selection()
            .filter(|s| Arc::ptr_eq(&s.owner.0, &self.0))
            .ok_or(CLOSED)
    }

    pub(super) fn active<'a>(
        &self,
        state: &'a mut EditorState,
    ) -> Result<&'a mut Selection, &'static str> {
        if let Some(reason) = self.selection(state)?.script.blocked() {
            return Err(reason);
        }
        state.resource_picker.as_deref_mut().ok_or(CLOSED)
    }

    /// 保留草稿与阅读位置。隐藏时暂停播放，断开旧窗口已排队的事件。
    pub fn hide(&self, state: &mut EditorState) -> Result<(), &'static str> {
        self.selection(state)?;
        let world = WorldSource::capture(state);
        let selection = state.resource_picker.as_deref_mut().ok_or(CLOSED)?;
        Arc::make_mut(&mut selection.owner.0);
        // 横跨分组的旧行也不能在恢复时接管检查器。换行标识，不重读目录或资源。
        if !selection.report.by_path.is_empty() {
            let scan = Arc::new(super::super::Scan {
                world,
                picker: true,
            });
            for row in selection.report.by_path.values_mut().flatten() {
                row.scan = scan.clone();
            }
        }
        if let Some(model) = selection.candidate.as_mut().and_then(|c| c.model.as_mut()) {
            model.hide();
        }
        match &mut selection.script {
            ScriptPane::Preview => {}
            ScriptPane::Reading(reader) => reader.hide(),
            ScriptPane::Creating(draft) => draft.hide(),
        }
        Ok(())
    }

    pub fn search(&self, state: &mut EditorState, query: &str) -> Result<(), &'static str> {
        query.clone_into(&mut self.active(state)?.query);
        Ok(())
    }

    pub fn edit_name(&self, state: &mut EditorState, name: &str) -> Result<(), &'static str> {
        let Target::Create(draft) = &mut self.active(state)?.target else {
            return Err("Open Add Model first.");
        };
        name.clone_into(&mut draft.name);
        Ok(())
    }

    pub fn choose(
        &self,
        state: &mut EditorState,
        library: &Library,
        path: &str,
    ) -> Result<(), &'static str> {
        let slot = self.active(state)?.slot();
        let actual = library
            .resolve(slot, path)
            .ok_or("Choose an indexed file of the correct type.")?;
        let candidate = Candidate::read(state, library, slot, actual.to_owned());
        let selection = self.active(state)?;
        selection.detail = None;
        selection.candidate = Some(candidate);
        Ok(())
    }

    pub fn find_broken(&self, state: &mut EditorState) -> Result<(), &'static str> {
        if matches!(self.selection(state)?.target, Target::Create(_)) {
            return Err("Open References first.");
        }
        let selection = self.active(state)?;
        selection.detail = None;
        selection.candidate = None;
        Ok(())
    }

    pub fn refresh(
        &self,
        state: &mut EditorState,
        library: &Library,
        assets: &[AssetEntry],
    ) -> Result<(), &'static str> {
        self.active(state)?;
        Self::reload(state, library, assets)
    }

    /// 调用方已核对当前活动的选择器或阅读器。
    pub(super) fn reload(
        state: &mut EditorState,
        library: &Library,
        assets: &[AssetEntry],
    ) -> Result<(), &'static str> {
        let mut selection = state.resource_picker.take().ok_or(CLOSED)?;
        selection.refresh_report(state, library, assets);
        if let Some(previous) = selection.candidate.take() {
            selection.candidate = Some(Candidate::read(
                state,
                library,
                selection.slot(),
                previous.path,
            ));
        }
        if matches!(selection.script, ScriptPane::Reading(_)) {
            // 刷新重新定位到新诊断。无法读取时回到预览显示错误。
            selection.script = if selection.script_preview().is_some() {
                ScriptPane::Reading(Box::default())
            } else {
                ScriptPane::Preview
            };
        }
        state.resource_picker = Some(selection);
        Ok(())
    }

    /// 关闭请求不能代替显式取消。仅查看过默认名称的预览可以直接关闭。
    pub fn close(&self, state: &mut EditorState) -> Result<(), &'static str> {
        state.ensure_resources_ready()?;
        self.cancel(state)
    }

    pub fn cancel(&self, state: &mut EditorState) -> Result<(), &'static str> {
        if self
            .selection(state)?
            .script_draft()
            .is_some_and(create::Draft::pending)
        {
            return Err(create::UNSAVED);
        }
        state.resource_picker = None;
        Ok(())
    }

    pub fn apply(&self, state: &mut EditorState, library: &Library) -> Result<Change, String> {
        self.commit(state, |s, state| s.apply(state, library))
    }

    pub fn clear(&self, state: &mut EditorState) -> Result<Change, String> {
        self.commit(state, |s, state| s.clear(state))
    }

    fn commit(
        &self,
        state: &mut EditorState,
        apply: impl FnOnce(&mut Selection, &mut EditorState) -> Result<Change, String>,
    ) -> Result<Change, String> {
        self.active(state)?;
        let mut selection = state.resource_picker.take().ok_or(CLOSED)?;
        let result = apply(&mut selection, state);
        if result.is_err() {
            state.resource_picker = Some(selection);
        }
        result
    }
}
