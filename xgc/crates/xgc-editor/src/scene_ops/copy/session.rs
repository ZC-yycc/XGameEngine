//! 另存工作页只保留一份输入和审核。确认、取消和目录选择都要认出发起它们的那次操作。
use super::{EditorState, ProjectCopy};
use crate::scene_ops::form::Browser;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use xgc_store::project::CopyReview;

const EXPIRED: &str = "Copy review changed. Review the destination again.";
const BROWSING: &str = "Finish choosing the parent folder first.";

#[derive(Default)]
pub struct Session {
    destination: PathBuf,
    browser: Option<Browser>,
    review: Option<ProjectCopy>,
    action: Option<Action>,
}

impl Session {
    fn renew(&mut self) -> Action {
        let next = Action(Arc::new(()));
        self.action = Some(next.clone());
        next
    }

    pub fn action(&self) -> Option<Action> {
        self.action.clone()
    }

    pub fn destination(&self) -> &Path {
        &self.destination
    }

    pub fn review(&self) -> Option<&ProjectCopy> {
        self.review.as_ref()
    }

    pub fn browser(&self) -> Option<&Browser> {
        self.browser.as_ref()
    }
}

impl EditorState {
    pub fn project_copy(&self) -> Option<&Session> {
        self.project_copy.as_deref()
    }

    pub fn open_project_copy(&mut self) -> Result<Action, String> {
        self.check_copy_source()?;
        self.leave.interrupt();
        Ok(self.project_copy.get_or_insert_with(Box::default).renew())
    }

    pub fn review_project_copy(&mut self, destination: &Path) -> Result<Action, String> {
        // 即使目标无效、文件读取失败或草稿已不可用，原计划也不得复活。
        self.project_copy = None;
        self.check_copy_source()?;
        self.leave.interrupt();
        let mut form = Box::new(Session {
            destination: destination.to_owned(),
            ..Default::default()
        });
        let action = form.renew();
        self.project_copy = Some(form);
        action.review(self)
    }
}

#[derive(Clone)]
pub struct Action(Arc<()>);

impl Action {
    pub fn view<'a>(&self, state: &'a EditorState) -> Result<&'a Session, &'static str> {
        state
            .project_copy()
            .filter(|s| {
                s.action
                    .as_ref()
                    .is_some_and(|a| Arc::ptr_eq(&a.0, &self.0))
            })
            .ok_or(EXPIRED)
    }

    fn edit<'a>(&self, state: &'a mut EditorState) -> Result<&'a mut Session, &'static str> {
        self.view(state)?;
        state.project_copy.as_deref_mut().ok_or(EXPIRED)
    }

    pub fn current(&self, state: &EditorState) -> bool {
        self.view(state)
            .is_ok_and(|s| s.browser.is_none() && s.review().is_some_and(|r| r.current(state)))
    }

    pub fn can_save(&self, state: &EditorState) -> bool {
        self.view(state)
            .is_ok_and(|s| s.browser.is_none() && s.review().is_some_and(|r| r.can_save(state)))
    }

    pub fn set_destination(
        &self,
        state: &mut EditorState,
        path: PathBuf,
    ) -> Result<Action, &'static str> {
        let form = self.edit(state)?;
        if form.browser.is_some() {
            return Err(BROWSING);
        }
        form.destination = path;
        form.review = None;
        Ok(form.renew())
    }

    pub fn review(&self, state: &mut EditorState) -> Result<Action, String> {
        let form = self.edit(state)?;
        if form.browser.is_some() {
            return Err(BROWSING.into());
        }
        form.review = None;
        let action = form.renew();
        let path = form.destination.clone();
        let review = state.prepare_project_copy(&path).map_err(|_| {
            "Check the source and choose a new folder outside projects and releases."
        })?;
        action.edit(state)?.review = Some(review);
        Ok(action)
    }

    pub fn use_draft(
        &self,
        state: &mut EditorState,
        checked: bool,
    ) -> Result<Action, &'static str> {
        if !self.current(state) {
            return Err(EXPIRED);
        }
        let form = self.edit(state)?;
        let review = form.review.as_mut().ok_or(EXPIRED)?;
        if !review.plan.scene_conflict() {
            return Err("No external scene conflict.");
        }
        review.accept_draft = checked;
        Ok(form.renew())
    }

    /// 停靠或隐藏不重读工程。复显时使用新操作，隐藏前排队的确认失效。
    pub fn hide(&self, state: &mut EditorState) -> Result<(), &'static str> {
        let form = self.edit(state)?;
        form.action = None;
        Ok(())
    }

    /// Esc 退出工作页后保留路径，丢弃旧审核和使用草稿的授权。浏览中只退回表单。
    pub fn escape(&self, state: &mut EditorState) -> Result<(), &'static str> {
        let form = self.edit(state)?;
        if form.browser.take().is_some() {
            form.renew();
        } else {
            form.review = None;
            form.action = None;
        }
        Ok(())
    }

    /// 在目录浏览器内取消只返回表单。再次取消才关闭工作页，释放审核和输入。
    pub fn cancel(&self, state: &mut EditorState) -> Result<(), &'static str> {
        let form = self.edit(state)?;
        if form.browser.take().is_some() {
            form.renew();
        } else {
            state.project_copy = None;
        }
        Ok(())
    }

    pub fn browse(&self, state: &mut EditorState) -> Result<Action, &'static str> {
        let form = self.view(state)?;
        let start = form
            .destination
            .parent()
            .filter(|path| path.is_absolute())
            .or_else(|| state.project_root().and_then(Path::parent))
            .ok_or("Choose a parent folder.")?;
        let browser = Browser::new(start);
        let form = self.edit(state)?;
        form.browser = Some(browser);
        Ok(form.renew())
    }

    pub fn read_folder(
        &self,
        state: &mut EditorState,
        folder: PathBuf,
    ) -> Result<Action, &'static str> {
        let form = self.edit(state)?;
        form.browser.as_mut().ok_or(EXPIRED)?.read(folder);
        Ok(form.renew())
    }

    pub fn use_folder(&self, state: &mut EditorState) -> Result<Action, &'static str> {
        let mut leaf = state
            .project_root()
            .and_then(Path::file_name)
            .ok_or(EXPIRED)?
            .to_owned();
        leaf.push("-Copy");
        let form = self.edit(state)?;
        let folder = form.browser.as_ref().ok_or(EXPIRED)?;
        if folder.error || !folder.folder.is_dir() {
            return Err("Choose an existing parent folder.");
        }
        form.destination = folder.folder.join(leaf);
        form.browser = None;
        form.review = None;
        Ok(form.renew())
    }

    /// 失败后返回原草稿，必须重新核对清单才能再试。成功后返回实际提交的清单。
    pub fn commit(&self, state: &mut EditorState) -> Result<CopyReview, String> {
        let form = self.edit(state)?;
        if form.browser.is_some() {
            return Err(BROWSING.into());
        }
        let review = form.review.take().ok_or(EXPIRED)?;
        form.renew();
        state.commit_project_copy(&review).map_err(|_| {
            "Copy failed. Check the source, destination and disk space, then review again."
        })?;
        Ok(review.plan)
    }
}
