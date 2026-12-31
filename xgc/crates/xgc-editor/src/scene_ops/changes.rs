//! 场景评审以实体身份、组件类型和字段名对齐。忽略序列化顺序、修订号和派生姿态的连锁变化。
use super::draft::Draft;
use crate::{properties::describe, EditorState};
use std::{collections::BTreeMap, sync::Arc};
use xgc_base::EntityId;
use xgc_reflect::{Component, ComponentId, Value};
use xgc_world::{EntityData, GlobalTransform, Parent, SceneEnvironment, Transform, WorldData};

#[cfg(test)]
mod tests;

/// 只用于比较。按当前反射注册表补全默认值，不能将裁掉派生值的副本交给保存入口。
pub(super) fn normalize(state: &EditorState, bytes: &[u8]) -> Option<WorldData> {
    let data = xgc_store::decode_world_json(bytes).ok()?;
    let mut world = state.world.empty_with_same_components();
    world.restore_world_data(&data).ok()?;
    xgc_sim::HierarchySystem::refresh_scene_globals(&mut world);
    Some(authored(world.world_data()))
}

pub(super) fn authored(mut data: WorldData) -> WorldData {
    for item in &mut data.entities {
        item.revision = 0;
        let derived = item
            .components
            .iter()
            .any(|c| matches!(c.component, Transform::ID | Parent::ID));
        item.components.sort_unstable_by_key(|c| c.component);
        for component in &mut item.components {
            if derived && component.component == GlobalTransform::ID {
                component.fields.clear();
            }
            component.fields.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        }
    }
    data
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Conflict,
    Local,
    Disk,
    Both,
}

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Conflict => "Conflict",
            Self::Local => "Local",
            Self::Disk => "Disk",
            Self::Both => "Both",
        }
    }
}

// 冲突级别、显示文字和排序都会变。只有对象、组件与原始字段名共同标识评审目标。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Target {
    pub id: Option<EntityId>,
    pub component: Option<u32>,
    pub field: Option<String>,
}

#[derive(PartialEq)]
pub struct Row {
    pub target: Target,
    pub field: String,
    pub kind: Kind,
    /// 依次为上次读取或保存的原文、编辑草稿、磁盘现状。缺失值与空字符串不同。
    pub values: [Option<String>; 3],
}

struct Report {
    draft: Draft,
    environment: SceneEnvironment,
    disk: Vec<u8>,
    rows: Vec<Row>,
    counts: [usize; 4],
    disk_changed: bool,
}

type Parts<'a, T> = [Option<&'a T>; 3];

fn classify<T: PartialEq>([base, local, disk]: Parts<'_, T>) -> Option<Kind> {
    match (base != local, base != disk) {
        (false, false) => None,
        (true, false) => Some(Kind::Local),
        (false, true) => Some(Kind::Disk),
        (true, true) if local == disk => Some(Kind::Both),
        (true, true) => Some(Kind::Conflict),
    }
}

// 整个实体或组件消失时，删除与另一边的修改也必须算冲突。新增时保留各字段的明细。
fn structure<T: PartialEq>(
    rows: &mut Vec<Row>,
    id: EntityId,
    component: Option<u32>,
    label: &str,
    parts: Parts<'_, T>,
) {
    if parts.iter().all(Option::is_some) {
        return;
    }
    let Some(kind) = classify(parts) else {
        return;
    };
    rows.push(Row {
        target: Target {
            id: Some(id),
            component,
            field: None,
        },
        field: label.into(),
        kind,
        values: parts.map(|item| {
            item.map(|v| {
                if parts[0].is_none() {
                    "Added"
                } else if Some(v) == parts[0] {
                    "Present"
                } else {
                    "Modified"
                }
                .to_owned()
            })
        }),
    });
}

fn compare(state: &EditorState, versions: [Vec<EntityData>; 3]) -> Vec<Row> {
    let mut entities = BTreeMap::new();
    for (index, version) in versions.iter().enumerate() {
        for e in version {
            entities.entry(e.id).or_insert([None; 3])[index] = Some(e);
        }
    }
    let mut rows = Vec::new();
    for (id, items) in entities {
        if classify(items).is_none() {
            continue;
        }
        structure(&mut rows, id, None, "Object", items);
        let mut components = BTreeMap::new();
        for (side, item) in items.into_iter().enumerate() {
            if let Some(entity) = item {
                for c in &entity.components {
                    components.entry(c.component.0).or_insert([None; 3])[side] = Some(c);
                }
            }
        }
        for (key, parts) in components {
            if classify(parts).is_none() {
                continue;
            }
            let name = state
                .component_registry()
                .get(ComponentId(key))
                .map_or_else(|| format!("Component {key}"), |s| s.name.clone());
            structure(&mut rows, id, Some(key), &name, parts);
            let mut fields = BTreeMap::<&str, Parts<'_, Value>>::new();
            for (side, component) in parts.into_iter().enumerate() {
                if let Some(c) = component {
                    for (field, value) in &c.fields {
                        fields.entry(field).or_default()[side] = Some(value);
                    }
                }
            }
            for (field, values) in fields {
                if let Some(kind) = classify(values) {
                    rows.push(Row {
                        target: Target {
                            id: Some(id),
                            component: Some(key),
                            field: Some(field.into()),
                        },
                        field: format!("{name}.{field}"),
                        kind,
                        values: values.map(|v| v.map(describe)),
                    });
                }
            }
        }
    }
    rows
}

impl Row {
    pub fn owner(&self) -> String {
        self.target
            .id
            .map_or_else(|| "Scene".into(), |id| format!("#{id}"))
    }
}

// 灯按顺序占槽且没有实体身份。顺序变化会同时替换多盏有效灯，整份灯表作为一次变更。
fn lighting(env: &SceneEnvironment) -> String {
    let mut s = format!("Ambient {:?}", env.ambient);
    for (i, l) in env.lights.iter().enumerate() {
        s.push_str(&format!(
            "\n{}   {}   {:?}   Intensity {}   Color {:?}\nPosition {:?}   Direction {:?}   Range {}   Shadow {}   Resolution {}",
            i + 1, l.name, l.kind, l.intensity, l.color, l.position, l.direction, l.range,
            l.casts_shadow, l.shadow_resolution
        ));
    }
    s
}

const STALE: &str = "Changes are out of date. Refresh Diff first.";
const READ: &str = "Could not read the scene on disk.";

fn versions(state: &EditorState) -> Result<(&[u8], Vec<u8>), &'static str> {
    if state.is_playing() {
        return Err("Stop Play to compare the editable scene.");
    }
    let file = state
        .file
        .as_ref()
        .ok_or("Save a scene before comparing changes.")?;
    state.check_scene_binding(None)?;
    if let Some(project) = &state.project {
        project
            .ensure_native_plugins_unchanged()
            .map_err(|_| "Plugin files changed. Reopen the project.")?;
        if let Some(scene) = &state.scene {
            if project.canonical_scene_path(scene).as_ref().ok() != Some(&file.path) {
                return Err("Scene location changed. Check the project and try again.");
            }
        }
    }
    Ok((&file.bytes, std::fs::read(&file.path).map_err(|_| READ)?))
}

impl Report {
    fn read(state: &EditorState) -> Result<Self, &'static str> {
        let (saved, disk) = versions(state)?;
        let base = normalize(state, saved).ok_or("Could not read the saved scene snapshot.")?;
        let disk_changed = disk != saved;
        let other = if disk_changed {
            normalize(state, &disk).ok_or(READ)?
        } else {
            base.clone()
        };
        let local = authored(state.world.world_data());
        let mut rows = compare(state, [base.entities, local.entities, other.entities]);
        let lighting_versions = [
            Some(&base.environment),
            Some(&local.environment),
            Some(&other.environment),
        ];
        if let Some(kind) = classify(lighting_versions) {
            rows.push(Row {
                target: Target {
                    id: None,
                    component: None,
                    field: None,
                },
                field: "Lighting".into(),
                kind,
                values: lighting_versions.map(|v| v.map(lighting)),
            });
        }
        rows.sort_by_key(|r| r.kind);
        let mut counts = [0; 4];
        for row in &rows {
            counts[row.kind as usize] += 1;
        }
        Ok(Self {
            environment: local.environment,
            draft: Draft::capture(state),
            disk,
            rows,
            counts,
            disk_changed,
        })
    }
}

impl Row {
    pub fn text(&self) -> String {
        let mut line = format!("{}  {}  {}", self.owner(), self.field, self.kind.title());
        for (label, v) in ["Base", "Local", "Disk"].into_iter().zip(&self.values) {
            line.push_str(&format!(
                "\n{label}  {}",
                v.as_deref().unwrap_or("(missing)")
            ));
        }
        line
    }
}

/// 只在打开、主动刷新和定位时读取磁盘。筛选、复制和重排均复用本次报告。
pub struct Changes {
    scene: crate::authoring::SceneToken,
    path: std::path::PathBuf,
    report: Option<Report>,
    filter: Option<Kind>,
    query: String,
    selected: Option<Target>,
    focus: Arc<()>,
}

/// 从开始操作到执行都绑定同一次选择，重读或改选后不得复用。
pub struct Focus(Arc<()>);

#[derive(Debug, PartialEq, Eq)]
pub enum Reveal {
    Object(EntityId),
    Field(EntityId, ComponentId, String),
    Lighting,
}

impl Changes {
    pub fn open(state: &EditorState) -> Result<Self, &'static str> {
        let report = Report::read(state)?;
        let selected = report.rows.first().map(|r| r.target.clone());
        Ok(Self {
            scene: state.scene_context.clone(),
            path: state.path().ok_or(READ)?.to_owned(),
            report: Some(report),
            selected,
            query: String::new(),
            filter: None,
            focus: Arc::default(),
        })
    }
    pub fn refresh(&mut self, state: &EditorState) -> Result<(), &'static str> {
        self.report = None;
        Arc::make_mut(&mut self.focus);
        self.scene.check(state)?;
        if state.path() != Some(&self.path) {
            return Err(STALE);
        }
        self.report = Some(Report::read(state)?);
        if self.selected.is_none() {
            self.choose_first();
        }
        Ok(())
    }
    pub fn disk_changed(&self) -> Option<bool> {
        self.report.as_ref().map(|r| r.disk_changed)
    }
    pub fn count(&self, kind: Kind) -> usize {
        self.report.as_ref().map_or(0, |r| r.counts[kind as usize])
    }
    pub fn visible(&self) -> impl Iterator<Item = &Row> {
        self.report
            .iter()
            .flat_map(|r| r.rows.iter())
            .filter(|row| {
                self.filter.is_none_or(|k| k == row.kind)
                    && (self.query.is_empty()
                        || row.field.to_lowercase().contains(&self.query)
                        || row.owner().to_lowercase().contains(&self.query)
                        || row
                            .values
                            .iter()
                            .flatten()
                            .any(|v| v.to_lowercase().contains(&self.query)))
            })
    }
    pub fn selected(&self) -> Option<&Row> {
        self.visible()
            .find(|r| Some(&r.target) == self.selected.as_ref())
    }
    fn choose_first(&mut self) {
        let first = self.visible().next().map(|r| r.target.clone());
        self.selected = first;
    }
    pub fn filter(&mut self, kind: Option<Kind>, query: &str) {
        let query = query.trim().to_lowercase();
        if (self.filter, &self.query) == (kind, &query) {
            return;
        }
        Arc::make_mut(&mut self.focus);
        self.filter = kind;
        self.query = query;
        // 只有用户主动更换筛选条件才允许改选首项。刷新时原目标消失就保持未选中。
        if self.selected().is_none() {
            self.choose_first();
        }
    }
    pub fn select(&mut self, target: &Target) -> bool {
        if !self.visible().any(|r| &r.target == target) {
            return false;
        }
        Arc::make_mut(&mut self.focus);
        self.selected = Some(target.clone());
        true
    }
    pub fn focus(&self) -> Option<Focus> {
        self.selected().map(|_| Focus(self.focus.clone()))
    }
    pub fn reveal(
        &mut self,
        state: &mut EditorState,
        focus: Focus,
        field: bool,
    ) -> Result<Reveal, &'static str> {
        if !Arc::ptr_eq(&self.focus, &focus.0) {
            return Err(STALE);
        }
        let row = self.selected().ok_or(STALE)?;
        let report = self.report.as_ref().ok_or(STALE)?;
        if !report.draft.current(state) || &report.environment != state.world.environment() {
            return Err(STALE);
        }
        // 格式化后的字段可能同文，磁盘版本必须按原始字节复核。
        let (saved, disk) = versions(state)?;
        if disk != report.disk || (disk != saved) != report.disk_changed {
            return Err(STALE);
        }
        let Some(id) = row.target.id else {
            return if field {
                Err("Select an object field.")
            } else {
                Ok(Reveal::Lighting)
            };
        };
        if state.world.entity_data(id).is_none() {
            return Err("Object is missing from the draft.");
        }
        let destination = if field {
            if state.inspector_pin().is_some_and(|p| p != id) {
                return Err("Unlock Inspector to inspect another object.");
            }
            let Some((component, name)) = row.target.component.zip(row.target.field.as_ref())
            else {
                return Err("Select a field.");
            };
            let component = ComponentId(component);
            if row.values[1].is_none()
                || !state
                    .inspector_for(id)
                    .iter()
                    .any(|c| c.id == component.0 && c.fields.iter().any(|f| &f.schema.name == name))
            {
                return Err("Field is missing from the draft.");
            }
            Reveal::Field(id, component, name.clone())
        } else {
            Reveal::Object(id)
        };
        state.select(Some(id));
        self.report.as_mut().ok_or(STALE)?.draft = Draft::capture(state);
        Ok(destination)
    }
}
