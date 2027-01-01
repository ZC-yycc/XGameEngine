//! 分组、树和表格用已注册的控件组合。层级与排序只改变投影，行身份由调用方提供。
use super::{WidgetId, WidgetTree};
use crate::{
    input::{Action, Reply},
    layout::{Flow, LayoutSpec, Length},
    Button, Container, TableRow, TreeRow, VirtualList,
};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    hash::Hash,
    rc::Rc,
};
use xgc_reflect::{FieldPath, Value};

pub struct Group {
    pub header: WidgetId,
    pub body: WidgetId,
}
impl Group {
    pub fn mount(
        t: &mut WidgetTree,
        parent: WidgetId,
        title: &str,
        body: Container,
    ) -> Result<Self, String> {
        let header = t.mount(parent, TreeRow::group(title, true))?;
        let body = t.mount(parent, body)?;
        Ok(Self { header, body })
    }
    pub fn sync(&self, t: &mut WidgetTree) -> Result<bool, String> {
        let open = t
            .get::<TreeRow>(self.header)
            .ok_or("The group was removed.")?
            .expanded;
        let mut spec = t.layout_spec(self.body)?;
        spec.height = if open {
            Length::Auto
        } else {
            Length::Fixed(0.)
        };
        if !open {
            t.release_input(self.body);
        }
        t.set_layout(self.body, spec)
    }
}

pub struct Outline<K> {
    list: VirtualList<K, TreeRow>,
    nodes: Vec<(K, u32)>,
    indices: HashMap<K, usize>,
    folded: HashSet<K>,
}
impl<K: Copy + Eq + Hash> Outline<K> {
    /// 输入为深度优先的稳定键与层级。新的一棵树应重新挂载。
    pub fn mount(
        t: &mut WidgetTree,
        parent: WidgetId,
        height: f64,
        nodes: Vec<(K, u32)>,
    ) -> Result<Self, String> {
        let mut indices = HashMap::new();
        let mut limit = 0;
        for (i, &(key, depth)) in nodes.iter().enumerate() {
            if depth > limit || indices.insert(key, i).is_some() {
                return Err("Provide unique tree rows in parent-first order.".into());
            }
            limit = depth.saturating_add(1);
        }
        let mut list = VirtualList::mount(t, parent, height)?;
        list.set_keys(nodes.iter().map(|&(key, _)| key).collect())?;
        Ok(Self {
            list,
            nodes,
            indices,
            folded: HashSet::new(),
        })
    }
    pub fn list(&self) -> &VirtualList<K, TreeRow> {
        &self.list
    }
    pub fn select(&mut self, t: &mut WidgetTree, key: Option<K>) -> Result<(), String> {
        self.list.select(t, key)
    }

    pub fn expand_all(&mut self, t: &mut WidgetTree, expand: bool) -> Result<(), String> {
        let path = FieldPath::parse("row.expanded").unwrap();
        for &(_, id) in self.list.rows() {
            if t.get::<TreeRow>(id)
                .is_some_and(|r| r.branch && r.expanded != expand)
            {
                t.write(id, &path, Value::Bool(expand))?;
            }
        }
        self.folded.clear();
        if !expand {
            for pair in self.nodes.windows(2) {
                if pair[0].1 < pair[1].1 {
                    self.folded.insert(pair[0].0);
                }
            }
        }
        self.project()
    }

    fn project(&mut self) -> Result<(), String> {
        let mut hidden = None;
        let mut order = Vec::new();
        for &(key, depth) in &self.nodes {
            if hidden.is_some_and(|limit| depth > limit) {
                continue;
            }
            hidden = self.folded.contains(&key).then_some(depth);
            order.push(key);
        }
        self.list.set_keys(order)
    }

    pub fn sync(
        &mut self,
        t: &mut WidgetTree,
        text: &mut dyn FnMut(&str, f64) -> [f64; 2],
        mut label: impl FnMut(K) -> String,
    ) -> Result<(), String> {
        // 先消费行激活，再更新投影。这样按下的父节点仍能选中，隐藏的子节点也会释放焦点。
        let mut dirty = false;
        for &(key, id) in self.list.rows() {
            let row = t.get::<TreeRow>(id).ok_or("The tree row was removed.")?;
            if row.branch {
                dirty |= if row.expanded {
                    self.folded.remove(&key)
                } else {
                    self.folded.insert(key)
                };
            }
        }
        for pass in 0..=usize::from(dirty) {
            if pass > 0 {
                self.project()?
            }
            self.list.sync(t, text, |key| {
                let i = self.indices[&key];
                let depth = self.nodes[i].1;
                TreeRow {
                    label: label(key),
                    depth,
                    branch: self.nodes.get(i + 1).is_some_and(|node| node.1 > depth),
                    expanded: !self.folded.contains(&key),
                }
            })?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sort {
    pub column: usize,
    pub descending: bool,
}
pub struct Table<K> {
    pub list: VirtualList<K, TableRow>,
    headers: Vec<WidgetId>,
    widths: Vec<f64>,
    sort: Rc<Cell<Option<Sort>>>,
}
impl<K: Copy + Eq + Hash> Table<K> {
    /// 末列填充余量。应用按字段的实际类型排序，避免按显示字符串比较数字。
    pub fn mount(
        t: &mut WidgetTree,
        parent: WidgetId,
        height: f64,
        columns: &[(&str, f64)],
        last: &str,
    ) -> Result<Self, String> {
        if columns
            .iter()
            .any(|&(s, w)| s.is_empty() || !w.is_finite() || w <= 0. || w > f32::MAX as f64)
            || last.is_empty()
            || !(0.0..=f32::MAX as f64).contains(&height)
        {
            return Err("Choose valid column names and sizes.".into());
        }
        let row = t.mount(parent, Container::default())?;
        t.set_layout(
            row,
            LayoutSpec {
                flow: Flow::Row,
                ..Default::default()
            },
        )?;
        let sort = Rc::new(Cell::new(None::<Sort>));
        let mut headers = Vec::new();
        for (column, (label, width)) in columns
            .iter()
            .map(|&(s, w)| (s, Length::Fixed(w)))
            .chain([(last, Length::Fill(1.))])
            .enumerate()
        {
            let id = t.mount(row, Button::new(label))?;
            t.set_layout(
                id,
                LayoutSpec {
                    width,
                    ..Default::default()
                },
            )?;
            let next = Rc::clone(&sort);
            t.on_input(id, move |e| {
                if matches!(e.action, Action::Activate { .. }) {
                    let descending = next
                        .get()
                        .is_some_and(|s| s.column == column && !s.descending);
                    next.set(Some(Sort { column, descending }));
                }
                Reply::Pass
            })?;
            headers.push(id);
        }
        Ok(Self {
            list: VirtualList::mount(t, parent, height)?,
            headers,
            widths: columns.iter().map(|(_, w)| *w).collect(),
            sort,
        })
    }
    pub fn headers(&self) -> &[WidgetId] {
        &self.headers
    }
    pub fn widths(&self) -> &[f64] {
        &self.widths
    }
    pub fn sort(&self) -> Option<Sort> {
        self.sort.get()
    }
    pub fn order(
        &mut self,
        mut keys: Vec<K>,
        mut compare: impl FnMut(usize, K, K) -> std::cmp::Ordering,
    ) -> Result<(), String> {
        if let Some(sort) = self.sort() {
            keys.sort_by(|&a, &b| {
                let ord = compare(sort.column, a, b);
                if sort.descending {
                    ord.reverse()
                } else {
                    ord
                }
            });
        }
        self.list.set_keys(keys)
    }
}
