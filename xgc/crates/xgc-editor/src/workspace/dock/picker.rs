//! 页签组和 Window 菜单共享检索。只在结果唯一时用回车激活。
use super::*;
use xgc_ui::{
    input::{Key, NamedKey},
    Button, Label, TextBox, VirtualList,
};

#[derive(Clone, Copy)]
enum Decision {
    Cancel,
    Enter,
    Open(Widget),
}

pub(super) struct Picker {
    root: Widget,
    input: Widget,
    list: VirtualList<Id, Button>,
    empty: Widget,
    ids: Vec<Id>,
    shown: Vec<Id>,
    query: Option<String>,
    decision: Rc<RefCell<Option<Decision>>>,
    paused: Option<Widget>,
}

impl Dock {
    /// 全局菜单也列出已隐藏和已关闭的实例。
    pub fn toggle_windows<T>(&mut self, t: &mut Tree, w: &Workspace<T>) -> Result<(), String> {
        if self
            .picker
            .as_ref()
            .is_some_and(|p| t.popup() == Some(p.root))
        {
            t.close_popup();
            return Ok(());
        }
        self.open_picker(t, w.registered().collect())
    }

    pub fn results(&self) -> Option<&[Id]> {
        self.picker.as_ref().map(|p| p.shown.as_slice())
    }

    pub(super) fn open_picker(&mut self, t: &mut Tree, ids: Vec<Id>) -> Result<(), String> {
        if self.picker.is_some() || t.popup().is_some() || t.keyboard().interrupted {
            return Ok(());
        }
        // 对话框只暂停原输入，不得提交或清空正文中的草稿。
        let mut focus = t.focused();
        let mut paused = None;
        while let Some(id) = focus {
            if self.bodies.values().any(|&body| id == body) {
                paused = Some(id);
                t.set_branch_active(id, false)?;
                break;
            }
            focus = t.parent(id)?;
        }
        let root = t.mount(
            self.root,
            Container {
                padding: 8.,
                gap: 6.,
            },
        )?;
        self.colors.insert(
            root,
            Look {
                face: Face::Panel,
                ..Default::default()
            },
        );
        let input = t.mount(root, TextBox::new("Find a window", ""))?;
        t.set_layout(
            input,
            LayoutSpec {
                height: Length::Fixed(30.),
                ..Default::default()
            },
        )?;
        self.colors.insert(
            input,
            Look {
                icon: Some(Icon::Search),
                ..Default::default()
            },
        );
        let empty = t.mount(root, Label::new("No matching windows"))?;
        let list = VirtualList::mount(t, root, 1.)?;
        let decision = Rc::new(RefCell::new(None));
        let keys = decision.clone();
        t.on_input(root, move |e| {
            if e.phase == Phase::Capture
                && matches!(e.action, Action::Activate { .. })
                && e.target.widget != input
            {
                keys.replace(Some(Decision::Open(e.target.widget)));
                return Reply::Handled;
            }
            if let Action::Key(key) = e.action {
                if key.pressed && key.modifiers.is_empty() && !key.repeat {
                    let pending = match &key.key {
                        Key::Named(NamedKey::Escape) => Decision::Cancel,
                        Key::Named(NamedKey::Enter) if e.target.widget == input => Decision::Enter,
                        _ => return Reply::Pass,
                    };
                    *keys.borrow_mut() = Some(pending);
                    return Reply::Handled;
                }
            }
            Reply::Pass
        })?;
        t.open_popup(root)?;
        t.begin_edit(input, String::new())?;
        self.picker = Some(Picker {
            root,
            input,
            list,
            empty,
            ids,
            shown: Vec::new(),
            query: None,
            decision,
            paused,
        });
        Ok(())
    }

    pub(super) fn update_picker<T>(
        &mut self,
        t: &mut Tree,
        w: &mut Workspace<T>,
        bounds: [f64; 2],
        measure: &mut Measure<'_>,
    ) -> Result<(), String> {
        let Some(p) = self.picker.as_mut() else {
            return Ok(());
        };
        t.set_layout(
            p.root,
            LayoutSpec {
                width: Length::Fixed(bounds[0].min(340.)),
                height: Length::Fixed(bounds[1].min(464.)),
                ..Default::default()
            },
        )?;
        let decision = p.decision.take();
        let choice = if t.popup() != Some(p.root) {
            None
        } else {
            let live = t.draft().filter(|_| t.focused() == Some(p.input));
            if p.query.is_none() || live.is_some() {
                let text = live.map_or("", |draft| draft.text());
                let query = text.trim().to_ascii_lowercase();
                if p.query.as_ref() != Some(&query) {
                    p.shown = p
                        .ids
                        .iter()
                        .copied()
                        .filter(|id| id.title().to_ascii_lowercase().contains(&query))
                        .collect();
                    p.list.set_keys(p.shown.clone())?;
                    t.scroll_to(p.list.view(), [0., 0.])?;
                    p.query = Some(query);
                }
            }
            let h = (bounds[1].min(464.) - 58.).max(0.);
            let empty = p.shown.is_empty();
            t.set_layout(
                p.empty,
                LayoutSpec {
                    height: Length::Fixed(if empty { 28. } else { 0. }),
                    ..Default::default()
                },
            )?;
            let mut spec = t.layout_spec(p.list.view())?;
            spec.height = Length::Fixed(if empty { 0. } else { h });
            t.set_layout(p.list.view(), spec)?;
            for &(_, row) in p.list.rows() {
                self.colors.remove(&row);
            }
            p.list
                .sync(t, measure, |id| Button::new(id.title().as_ref()))?;
            for &(id, row) in p.list.rows() {
                self.colors.insert(
                    row,
                    Look {
                        face: Face::Column,
                        selected: self.groups.iter().any(|g| g.active == id),
                        ..Default::default()
                    },
                );
            }
            match decision {
                Some(Decision::Open(row)) => p
                    .list
                    .rows()
                    .iter()
                    .find_map(|&(id, button)| (button == row).then_some(id)),
                Some(Decision::Cancel) => None,
                Some(Decision::Enter) if p.shown.len() == 1 => Some(p.shown[0]),
                _ => return Ok(()),
            }
        };
        let p = self.picker.take().unwrap();
        if t.popup() == Some(p.root) {
            t.close_popup();
        }
        self.colors.remove(&p.root);
        self.colors.remove(&p.input);
        for &(_, row) in p.list.rows() {
            self.colors.remove(&row);
        }
        t.destroy(p.root)?;
        if let Some(body) = p.paused {
            t.set_branch_active(body, true)?;
        }
        if let Some(id) = choice {
            w.show(id)?;
        }
        Ok(())
    }
}
