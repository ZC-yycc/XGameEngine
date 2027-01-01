//! 等高行复用列布局与滚动条。只在视口附近创建实际控件，行键由调用方提供。
use super::{Flow, LayoutSpec, LayoutStats, Length, WidgetId, WidgetTree};
use crate::{Container, Control, ControlType};
use std::{
    cell::RefCell, collections::HashMap, hash::Hash, marker::PhantomData, rc::Rc, sync::OnceLock,
};
use xgc_reflect::ReflectValue;

mod input;
use input::Intent;

/// 每侧额外保留的行数。行高使用当前主题的控件高度。
#[derive(Debug, ReflectValue)]
pub struct ListView {
    #[field(range = (0.0, 16.0))]
    pub overscan: u32,
}

impl Default for ListView {
    fn default() -> Self {
        Self { overscan: 1 }
    }
}

impl Control for ListView {
    const ACCEPTS_CHILDREN: bool = true;

    fn control_type() -> &'static ControlType<Self> {
        static TYPE: OnceLock<ControlType<ListView>> = OnceLock::new();
        TYPE.get_or_init(|| ControlType::register("list", &[]).expect("列表属性声明无效"))
    }
}

#[derive(PartialEq)]
struct ActiveRange {
    rows: std::ops::Range<usize>,
    edit: Option<usize>,
    height: f64,
}

/// 只保存键与投影顺序，行内容由原模型提供。一个列表独占一个 ListView 的直接子项。
pub struct VirtualList<K, T> {
    view: WidgetId,
    gaps: [WidgetId; 3],
    order: Vec<K>,
    positions: HashMap<K, usize>,
    active: Vec<(K, WidgetId)>,
    selected: Option<K>,
    events: Rc<RefCell<Vec<Intent>>>,
    drag: Option<(f32, f64)>,
    reordered: bool,
    window: Option<ActiveRange>,
    row_type: PhantomData<T>,
}

impl<K: Copy + Eq + Hash, T: Control> VirtualList<K, T> {
    pub fn mount(tree: &mut WidgetTree, parent: WidgetId, height: f64) -> Result<Self, String> {
        let spec = LayoutSpec {
            height: Length::Fixed(height),
            scroll: [false, true],
            ..Default::default()
        };
        if !spec.valid() {
            return Err("Choose a valid list height.".into());
        }
        let view = tree.mount(parent, ListView::default())?;
        tree.set_layout(view, spec)?;
        // 上下留白和滚出视口的编辑行之间最多有三段空隙。留白不承接行输入。
        let mut gap = || tree.mount(view, Container::default());
        let gaps = [gap()?, gap()?, gap()?];
        let events = Rc::default();
        input::listen(tree, view, Rc::clone(&events))?;
        Ok(Self {
            view,
            gaps,
            order: Vec::new(),
            positions: HashMap::new(),
            active: Vec::new(),
            selected: None,
            events,
            drag: None,
            reordered: false,
            window: None,
            row_type: PhantomData,
        })
    }

    pub fn view(&self) -> WidgetId {
        self.view
    }
    pub fn keys(&self) -> &[K] {
        &self.order
    }
    pub fn rows(&self) -> &[(K, WidgetId)] {
        &self.active
    }
    pub fn selected(&self) -> Option<K> {
        self.selected
    }

    /// 过滤只改变投影。移除业务对象时由调用方同时清除该对象的选择。
    pub fn set_keys(&mut self, order: Vec<K>) -> Result<(), String> {
        if self.order == order {
            return Ok(());
        }
        let mut positions = HashMap::with_capacity(order.len());
        for (index, &key) in order.iter().enumerate() {
            if positions.insert(key, index).is_some() {
                return Err("List rows need unique keys.".into());
            }
        }
        self.reordered = true;
        self.window = None;
        self.positions = positions;
        self.order = order;
        Ok(())
    }

    pub fn row(&self, key: K) -> Option<WidgetId> {
        self.active
            .iter()
            .find_map(|&(k, id)| (key == k).then_some(id))
    }

    pub fn select(&mut self, tree: &mut WidgetTree, key: Option<K>) -> Result<(), String> {
        tree.node(self.view)?;
        if key.is_some_and(|k| !self.positions.contains_key(&k)) {
            return Err("Select a row in the current list.".into());
        }
        if self.selected != key {
            for k in [self.selected, key].into_iter().flatten() {
                if let Some(id) = self.row(k) {
                    tree.queue(id, super::Damage::PAINT);
                }
            }
            self.selected = key;
        }
        Ok(())
    }

    fn editing(&self, tree: &WidgetTree) -> Option<usize> {
        tree.draft()?;
        let mut id = tree.focused()?;
        while let Some(parent) = tree.parent(id).ok()? {
            if parent == self.view {
                let key = self.active.iter().find(|(_, row)| *row == id)?.0;
                return self.positions.get(&key).copied();
            }
            id = parent;
        }
        None
    }

    fn check(&self, tree: &WidgetTree) -> Result<usize, String> {
        let spec = tree.layout_spec(self.view)?;
        let children = tree.children(self.view)?;
        if spec.flow != Flow::Column
            || spec.scroll != [false, true]
            || !matches!(spec.height, Length::Fixed(_))
            || children.len() != self.active.len() + self.gaps.len()
            || self
                .gaps
                .iter()
                .copied()
                .chain(self.active.iter().map(|&(_, id)| id))
                .any(|id| tree.parent(id) != Ok(Some(self.view)))
        {
            return Err("Keep the list height fixed and let the list manage its rows.".into());
        }
        Ok(tree.get::<ListView>(self.view).unwrap().overscan as usize)
    }

    /// 在窗口首次布局后、绘制前调用。工厂提供新行属性和视口外键盘候选行的可用性，保留行沿用原编号与子树。
    /// 原地更新行内容使用控件属性路径。滚出视口的编辑行保留到提交或取消，过滤移除时取消。
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        text: &mut dyn FnMut(&str, f64) -> [f64; 2],
        mut make: impl FnMut(K) -> T,
    ) -> Result<LayoutStats, String> {
        let overscan = self.check(tree)?;
        let view = tree
            .layout
            .view
            .ok_or("Arrange the window before updating a list.")?;
        let height = view.theme.control_height;
        let extent = self.order.len() as f64 * height;
        if extent > f32::MAX as f64 {
            return Err("The list is too tall.".into());
        }
        let mut stats = tree.layout(view.size, view.scale, view.theme, text)?;
        let geometry = *tree.geometry(self.view).unwrap();
        let page = geometry.bounds.size()[1];

        if std::mem::take(&mut self.reordered) {
            tree.cancel_pointer_in(self.view);
            self.drag = None;
            self.events.borrow_mut().clear();
        }
        let (offset, focus) = self.input(tree, geometry, extent, view, &mut make)?;
        let len = self.order.len();
        let first = ((offset / height).floor() as usize).min(len);
        let end = (((offset + page) / height).ceil() as usize).min(len);
        let rows = if page > 0. {
            first.saturating_sub(overscan)..end.saturating_add(overscan).min(len)
        } else {
            0..0
        };
        let edit = self.editing(tree).filter(|i| !rows.contains(i));
        let window = ActiveRange { rows, edit, height };
        // 相同区间只更新滚动像素，不重建下标、编号数组或触发工厂。换序时 set_keys 已清空缓存。
        if self.window.as_ref() != Some(&window) {
            let mut indices: Vec<_> = window.rows.clone().collect();
            if let Some(i) = edit {
                indices.insert(indices.partition_point(|n| *n < i), i);
            }
            self.reconcile(tree, &indices, height, &mut make)?;
            self.window = Some(window);
        }
        for pass in 0..2 {
            let delta = tree.layout(view.size, view.scale, view.theme, text)?;
            stats.measured += delta.measured;
            stats.arranged += delta.arranged;
            stats.text_runs += delta.text_runs;
            if pass != 0 || !tree.scroll_to(self.view, [0., offset])? {
                break;
            }
        }
        if let Some(key) = focus {
            if let Some(id) = self.row(key) {
                tree.focus(Some(id))?;
                self.select(tree, Some(key))?;
            }
        }
        Ok(stats)
    }

    fn reconcile(
        &mut self,
        tree: &mut WidgetTree,
        indices: &[usize],
        height: f64,
        make: &mut impl FnMut(K) -> T,
    ) -> Result<(), String> {
        // 先校验全部新增属性，不能让单行校验错误销毁仍在使用的实例。
        let mut incoming = Vec::new();
        for &i in indices {
            let key = self.order[i];
            if self.row(key).is_none() {
                let item = make(key);
                T::control_type().validate_instance(&item)?;
                incoming.push(item);
            }
        }
        for &(key, id) in &self.active {
            if self
                .positions
                .get(&key)
                .is_none_or(|i| indices.binary_search(i).is_err())
            {
                tree.destroy(id)?;
            }
        }
        let mut items = incoming.into_iter();
        let mut next = Vec::with_capacity(indices.len());
        let mut cursor = 0;
        let mut slot = 0;
        let mut gaps = self.gaps.into_iter();
        for &i in indices {
            if i > cursor {
                place(
                    tree,
                    self.view,
                    gaps.next().unwrap(),
                    slot,
                    (i - cursor) as f64 * height,
                )?;
                slot += 1;
            }
            let key = self.order[i];
            let id = if let Some(id) = self.row(key) {
                id
            } else {
                let id = tree.mount(self.view, items.next().unwrap())?;
                input::row(tree, id, Rc::clone(&self.events))?;
                id
            };
            place(tree, self.view, id, slot, height)?;
            next.push((key, id));
            cursor = i + 1;
            slot += 1;
        }
        for id in gaps {
            place(
                tree,
                self.view,
                id,
                slot,
                (self.order.len() - cursor) as f64 * height,
            )?;
            cursor = self.order.len();
            slot += 1;
        }
        self.active = next;
        Ok(())
    }
}

fn place(
    tree: &mut WidgetTree,
    parent: WidgetId,
    id: WidgetId,
    index: usize,
    height: f64,
) -> Result<(), String> {
    if tree.children(parent)?[index] != id {
        tree.move_to(id, parent, index)?;
    }
    let mut spec = tree.layout_spec(id)?;
    spec.height = Length::Fixed(height);
    tree.set_layout(id, spec)?;
    Ok(())
}
