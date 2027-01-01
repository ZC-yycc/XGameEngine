//! 从脚本槽编辑草稿。检查只产生诊断和目标预览，不占用文件名、不写入工程。
use super::{Binding, EditorState, Picker, ScriptPane, Selection};
use crate::{assets_ops, resource_ops::ScriptPreview, scene_ops::project::current_manifest};
use std::{io::ErrorKind, path::Path, sync::Arc};
use xgc_base::path::normalize_project_relative;

pub(super) const BUSY: &str = "Return to the script list first.";
pub(super) const UNSAVED: &str = "Finish or discard the script draft first.";
const STALE: &str = "Script draft changed. Return to the current draft.";
const DIRECTORY: &str = "Check the project's script folder and its permissions.";
const NAME: &str = "Enter a valid file name without folders.";

#[derive(Clone)]
pub struct Handle(Arc<()>);

#[derive(Clone)]
pub struct Discard(Arc<()>);

// 检查和编辑共用同一份源码，只有主动检查才建立行索引。
enum Text {
    Editing(String),
    Checked(ScriptPreview),
}

pub struct Draft {
    owner: Handle,
    name: String,
    text: Text,
    confirmation: Option<Discard>,
}

impl Draft {
    pub fn handle(&self) -> Handle {
        self.owner.clone()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn source(&self) -> &str {
        match &self.text {
            Text::Editing(source) => source,
            Text::Checked(script) => &script.source,
        }
    }

    pub fn checked(&self) -> Option<&ScriptPreview> {
        match &self.text {
            Text::Checked(script) => Some(script),
            Text::Editing(_) => None,
        }
    }

    pub fn pending(&self) -> bool {
        !self.name.is_empty() || !self.source().is_empty()
    }

    pub fn confirmation(&self) -> Option<Discard> {
        self.confirmation.clone()
    }

    pub(super) fn hide(&mut self) {
        Arc::make_mut(&mut self.owner.0);
        self.confirmation = None;
    }
}

impl Selection {
    pub fn script_draft(&self) -> Option<&Draft> {
        match &self.script {
            ScriptPane::Creating(draft) => Some(draft),
            _ => None,
        }
    }
}

impl Picker {
    pub fn new_script(&self, state: &mut EditorState) -> Result<Handle, String> {
        let selection = self.selection(state)?;
        let field = selection
            .target
            .field()
            .filter(|f| matches!(f.slot, Binding::Script(_)))
            .ok_or("Select a script slot in Inspector.")?;
        field.check(state)?;
        state.project_root().ok_or("Open a project first.")?;
        let owner = Handle(Arc::new(()));
        self.active(state)?.script = ScriptPane::Creating(Box::new(Draft {
            owner: owner.clone(),
            name: String::new(),
            text: Text::Editing(String::new()),
            confirmation: None,
        }));
        Ok(owner)
    }
}

impl Handle {
    fn active<'a>(&self, state: &'a mut EditorState) -> Result<&'a mut Draft, &'static str> {
        state.resource_selection().ok_or(STALE)?;
        match &mut state.resource_picker.as_deref_mut().ok_or(STALE)?.script {
            ScriptPane::Creating(draft) if Arc::ptr_eq(&draft.owner.0, &self.0) => Ok(draft),
            _ => Err(STALE),
        }
    }

    pub fn edit_name(&self, state: &mut EditorState, name: &str) -> Result<(), &'static str> {
        let draft = self.active(state)?;
        if name != draft.name {
            name.clone_into(&mut draft.name);
            draft.confirmation = None;
        }
        Ok(())
    }

    pub fn edit_source(&self, state: &mut EditorState, source: &str) -> Result<(), &'static str> {
        let draft = self.active(state)?;
        if source != draft.source() {
            draft.text = Text::Editing(source.to_owned());
            draft.confirmation = None;
        }
        Ok(())
    }

    /// 即使尚未命名，也可以只检查语法。诊断始终指向当前草稿。
    pub fn check<'a>(&self, state: &'a mut EditorState) -> Result<&'a ScriptPreview, &'static str> {
        let draft = self.active(state)?;
        draft.confirmation = None;
        if let Text::Editing(text) = &mut draft.text {
            if text.trim().is_empty() {
                return Err("Enter Lua source first.");
            }
            draft.text = Text::Checked(ScriptPreview::check("Draft.lua", std::mem::take(text)));
        }
        draft.checked().ok_or(STALE)
    }

    /// 生成供作者复核的相对路径。结果不能替代存储层在工程锁内的创建校验。
    pub fn review(&self, state: &mut EditorState) -> Result<String, String> {
        if self.check(state)?.error.is_some() {
            return Err("Fix the Lua syntax error first.".into());
        }
        let selection = state.resource_selection().ok_or(STALE)?;
        selection.target.field().ok_or(STALE)?.check(state)?;
        let draft = selection.script_draft().ok_or(STALE)?;
        let project = state.project.as_ref().ok_or("Open a project first.")?;
        let mut disk = current_manifest(project)?;
        let loaded = project.manifest();
        if disk.next_entity_id >= loaded.next_entity_id {
            disk.next_entity_id = loaded.next_entity_id;
        }
        if &disk != loaded {
            return Err(
                "Project settings changed. Reopen the project before creating a file.".into(),
            );
        }
        let directory =
            normalize_project_relative(&loaded.content.scripts).map_err(|_| DIRECTORY)?;
        preview_path(project.root(), &directory, draft.name())
    }

    /// 空草稿直接返回。放弃确认仅属于本次请求，不能在修改、隐藏或重新打开后生效。
    pub fn back(&self, state: &mut EditorState) -> Result<Option<Discard>, &'static str> {
        let draft = self.active(state)?;
        if !draft.pending() {
            state.resource_picker.as_deref_mut().ok_or(STALE)?.script = ScriptPane::Preview;
            return Ok(None);
        }
        let token = Discard(Arc::new(()));
        draft.confirmation = Some(token.clone());
        Ok(Some(token))
    }
}

impl Discard {
    fn active<'a>(&self, state: &'a mut EditorState) -> Result<&'a mut Selection, &'static str> {
        let pending = state
            .resource_selection()
            .and_then(Selection::script_draft)
            .and_then(|d| d.confirmation.as_ref())
            .ok_or(STALE)?;
        if !Arc::ptr_eq(&self.0, &pending.0) {
            return Err(STALE);
        }
        state.resource_picker.as_deref_mut().ok_or(STALE)
    }

    pub fn keep(&self, state: &mut EditorState) -> Result<(), &'static str> {
        let ScriptPane::Creating(draft) = &mut self.active(state)?.script else {
            return Err(STALE);
        };
        draft.confirmation = None;
        Ok(())
    }

    pub fn discard(&self, state: &mut EditorState) -> Result<(), &'static str> {
        self.active(state)?.script = ScriptPane::Preview;
        Ok(())
    }
}

fn preview_path(root: &Path, directory: &str, name: &str) -> Result<String, String> {
    let stem = name.strip_suffix(".lua").unwrap_or(name);
    if stem.starts_with('.')
        || stem.contains('/')
        || normalize_project_relative(stem).as_deref() != Ok(stem)
    {
        return Err(NAME.into());
    }
    let relative = format!("{directory}/{stem}.lua");
    // 不穿过链接、隐藏目录或另一个工程去探测文件。尚未创建的目录保持原状。
    if directory.split('/').any(|part| part.starts_with('.')) {
        return Err(DIRECTORY.into());
    }
    let mut parent = root.to_owned();
    for part in directory.split('/') {
        parent.push(part);
        match parent.symlink_metadata() {
            Ok(m) if m.is_dir() && !assets_ops::is_hidden_or_link(&m) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(relative),
            _ => return Err(DIRECTORY.into()),
        }
        if occupied(&parent.join("project.xgc"))? {
            return Err(DIRECTORY.into());
        }
    }
    if occupied(&root.join(&relative))? {
        return Err("File already exists. Choose another name.".into());
    }
    if occupied(&root.join(format!("{relative}.meta")))? {
        return Err("Metadata already exists. Choose another name.".into());
    }
    Ok(relative)
}

fn occupied(path: &Path) -> Result<bool, &'static str> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(_) => Err(DIRECTORY),
    }
}
