//! 阅读器只持有检索与定位状态。原文、诊断和提交校验共用当前候选的同一份快照。
use super::{AssetEntry, EditorState, Library, Picker, Preview, ScriptPane, Selection};
use crate::resource_ops::ScriptPreview;
use std::{ops::Range, sync::Arc};

pub(super) const READ_ONLY: &str = "Return to the preview before editing script bindings.";
const STALE: &str = "Source changed. Reopen the script reader.";

impl ScriptPreview {
    /// 外部编辑器、编译器和行号列均从 1 开始。行尾符只在展示时排除。
    pub fn line(&self, number: usize) -> Option<&str> {
        let start = *self.lines.get(number.checked_sub(1)?)?;
        let end = self.lines.get(number).copied().unwrap_or(self.source.len());
        Some(self.source.get(start..end)?.trim_end_matches(['\r', '\n']))
    }

    pub fn error_line(&self) -> Option<usize> {
        let number = self.error.as_ref()?.span.as_ref()?.line as usize;
        self.line(number).map(|_| number)
    }

    /// 首次展开短预览时尽量把诊断置中。返回从 1 开始的行号范围，右端不包含。
    pub fn preview_lines(&self, count: usize) -> Range<usize> {
        let count = count.min(self.lines.len());
        let start = self
            .error_line()
            .unwrap_or(1)
            .saturating_sub(1 + count / 2)
            .min(self.lines.len() - count);
        start + 1..start + count + 1
    }
}

#[derive(Clone, Default)]
pub struct Handle(Arc<()>);

#[derive(Default)]
pub(super) struct Session {
    handle: Handle,
    query: String,
    hits: Vec<Hit>,
    current: usize,
}

impl Session {
    pub(super) fn hide(&mut self) {
        Arc::make_mut(&mut self.handle.0);
    }
}

impl Selection {
    pub fn script_preview(&self) -> Option<&ScriptPreview> {
        match self.preview()? {
            Ok(Preview::Script(script)) => Some(script),
            _ => None,
        }
    }

    pub fn reader(&self) -> Option<Handle> {
        match &self.script {
            ScriptPane::Reading(reader) => Some(reader.handle.clone()),
            _ => None,
        }
    }
}

impl Picker {
    pub fn expand_source(&self, state: &mut EditorState) -> Result<Handle, &'static str> {
        let selection = self.active(state)?;
        selection
            .script_preview()
            .ok_or("Select a readable script first.")?;
        let reader = Session::default();
        let handle = reader.handle.clone();
        selection.script = ScriptPane::Reading(Box::new(reader));
        Ok(handle)
    }
}

impl Handle {
    fn active<'a>(&self, state: &'a mut EditorState) -> Result<&'a mut Selection, &'static str> {
        state.resource_selection().ok_or(STALE)?;
        state
            .resource_picker
            .as_deref_mut()
            .filter(|s| {
                matches!(&s.script, ScriptPane::Reading(r) if Arc::ptr_eq(&self.0, &r.handle.0))
            })
            .ok_or(STALE)
    }

    /// 刷新须来自当前阅读窗口。旧操作失效，文件不可读时返回预览显示具体错误。
    pub fn refresh(
        &self,
        state: &mut EditorState,
        library: &Library,
        assets: &[AssetEntry],
    ) -> Result<Option<Handle>, &'static str> {
        self.active(state)?;
        Picker::reload(state, library, assets)?;
        Ok(state.resource_selection().and_then(Selection::reader))
    }

    pub fn back(&self, state: &mut EditorState) -> Result<(), &'static str> {
        self.active(state)?.script = ScriptPane::Preview;
        Ok(())
    }

    pub fn view<'a>(&self, state: &'a mut EditorState) -> Result<View<'a>, &'static str> {
        let s = self.active(state)?;
        let c = s.candidate.as_ref().ok_or(STALE)?;
        let Ok(Preview::Script(script)) = &c.preview else {
            return Err(STALE);
        };
        let ScriptPane::Reading(session) = &mut s.script else {
            return Err(STALE);
        };
        Ok(View {
            path: c.path(),
            script,
            session,
        })
    }
}

pub struct View<'a> {
    path: &'a str,
    script: &'a ScriptPreview,
    session: &'a mut Session,
}

/// 每个物理行只计第一次命中。范围是原文件中的 UTF-8 字节，停靠或换行后仍可直接定位。
#[derive(Debug, PartialEq, Eq)]
pub struct Hit {
    pub line: usize,
    pub bytes: Range<usize>,
}

impl View<'_> {
    pub fn path(&self) -> &str {
        self.path
    }

    pub fn script(&self) -> &ScriptPreview {
        self.script
    }

    pub fn query(&self) -> &str {
        &self.session.query
    }

    pub fn find(&mut self, query: &str) {
        let s = &mut *self.session;
        if s.query == query {
            return;
        }
        query.clone_into(&mut s.query);
        s.hits.clear();
        s.current = 0;
        if query.is_empty() {
            return;
        }
        let needle = query.to_lowercase();
        for (i, &start) in self.script.lines.iter().enumerate() {
            let line = i + 1;
            let Some(text) = self.script.line(line) else {
                continue;
            };
            if let Some(bytes) = first_match(text, &needle) {
                s.hits.push(Hit {
                    line,
                    bytes: start + bytes.start..start + bytes.end,
                });
            }
        }
    }

    pub fn hits(&self) -> &[Hit] {
        &self.session.hits
    }

    /// 人可读的命中序号和原文位置。无匹配时没有序号。
    pub fn current(&self) -> Option<(usize, &Hit)> {
        let index = self.session.current;
        Some((index + 1, self.hits().get(index)?))
    }

    pub fn reveal_byte(&self) -> Option<usize> {
        self.current()
            .map(|(_, hit)| hit.bytes.start)
            .or_else(|| self.script.error_line().map(|n| self.script.lines[n - 1]))
    }

    pub fn step(&mut self, backwards: bool) -> bool {
        let n = self.hits().len();
        if n == 0 {
            return false;
        }
        let i = self.session.current;
        self.session.current = if backwards {
            (i + n - 1) % n
        } else {
            (i + 1) % n
        };
        true
    }
}

fn first_match(text: &str, needle: &str) -> Option<Range<usize>> {
    let at = text.to_lowercase().find(needle)?;
    let end = at + needle.len();
    if text.is_ascii() {
        return Some(at..end);
    }
    // 小写映射可能改变 UTF-8 长度，也可能把一个字符展开。命中部分展开结果时仍取完整原字符。
    let mut pos = 0;
    let mut start = None;
    for (i, ch) in text.char_indices() {
        pos += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
        if pos > at {
            start.get_or_insert(i);
        }
        if pos >= end {
            return Some(start?..i + ch.len_utf8());
        }
    }
    None
}
