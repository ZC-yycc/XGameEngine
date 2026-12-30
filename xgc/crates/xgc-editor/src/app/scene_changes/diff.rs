//! 场景评审以实体身份、组件类型和字段名对齐。忽略序列化顺序、修订号和派生姿态的连锁变化。
use crate::{app::theme::describe, EditorState};
use std::collections::BTreeMap;
use xgc_base::EntityId;
use xgc_reflect::{Component, ComponentId, Value};
use xgc_world::{EntityData, GlobalTransform, SceneEnvironment, Transform};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Conflict,
    Local,
    Disk,
    Both,
}

impl Kind {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Conflict => "Conflict",
            Self::Local => "Local",
            Self::Disk => "Disk",
            Self::Both => "Both",
        }
    }
}

// 冲突级别、显示文字和排序都会变。只有对象、组件与原始字段名共同标识评审目标。
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Target {
    pub id: Option<EntityId>,
    pub component: Option<u32>,
    pub field: Option<String>,
}

#[derive(PartialEq)]
pub(super) struct Row {
    pub target: Target,
    pub field: String,
    pub kind: Kind,
    pub values: [Option<String>; 3],
}

pub(super) struct Report {
    pub environment: SceneEnvironment,
    pub revision: u64,
    pub rows: Vec<Row>,
    pub counts: [usize; 4],
    pub disk_changed: bool,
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
        let derived = components
            .get(&Transform::ID.0)
            .is_some_and(|s| s.iter().all(Option::is_some));
        for (key, parts) in components {
            if classify(parts).is_none() {
                continue;
            }
            let name = state
                .component_registry()
                .get(ComponentId(key))
                .map_or_else(|| format!("Component {key}"), |s| s.name.clone());
            structure(&mut rows, id, Some(key), &name, parts);
            if key == GlobalTransform::ID.0 && derived && parts.iter().all(Option::is_some) {
                continue;
            }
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
    pub(super) fn owner(&self) -> String {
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

impl Report {
    pub(super) fn read(state: &EditorState) -> Result<Self, &'static str> {
        if state.is_playing() {
            return Err("Stop Play to compare the editable scene.");
        }
        let file = state
            .file
            .as_ref()
            .ok_or("Save a scene before comparing changes.")?;
        if let (Some(project), Some(scene)) = (&state.project, &state.scene) {
            let active = xgc_store::ProjectSession::open(project.root())
                .and_then(|p| p.canonical_scene_path(scene));
            if active.as_ref().ok() != Some(&file.path) {
                return Err("Scene location changed. Check the project and try again.");
            }
        }
        let disk = std::fs::read(&file.path).map_err(|_| "Could not read the scene on disk.")?;
        // 使用与打开场景相同的注册表和姿态刷新。只在打开窗口、手动刷新和定位前读取。
        let normalize = |bytes: &[u8]| {
            let data = xgc_store::decode_world_json(bytes).ok()?;
            let mut world = state.world().empty_with_same_components();
            world.restore_world_data(&data).ok()?;
            xgc_sim::HierarchySystem::refresh_scene_globals(&mut world);
            Some(world.world_data())
        };
        let base = normalize(&file.bytes).ok_or("Could not read the saved scene snapshot.")?;
        let disk_changed = disk != file.bytes;
        let other = if disk_changed {
            normalize(&disk).ok_or("Could not read the scene on disk.")?
        } else {
            base.clone()
        };
        let local = state.world().world_data();
        let mut versions = [base.entities, local.entities, other.entities];
        for version in &mut versions {
            for item in version {
                item.revision = 0;
                item.components.sort_by_key(|c| c.component.0);
                for component in &mut item.components {
                    component.fields.sort_by(|a, b| a.0.cmp(&b.0));
                }
            }
        }
        let mut rows = compare(state, versions);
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
            revision: state.world().revision(),
            rows,
            counts,
            disk_changed,
        })
    }
}
