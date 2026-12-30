//! 按层名、状态名和转场条件对齐。列表下标仅用于本对象本次的字段路径。
use std::collections::{BTreeMap, BTreeSet};
use xgc_base::EntityId;
use xgc_reflect::{Component, FieldPath};
use xgc_world::{AnimationLayers, AnimationState, StateMachine, TransitionCondition, World};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
enum Item {
    Layer,
    Parameter(String),
    State(String),
    // 首尾相同而条件不同的两条边仍可分别调整。阈值和时长是编辑内容，不能作为身份。
    Transition(Option<String>, String, Option<(&'static str, String)>),
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub(super) struct Key {
    pub layer: Option<String>,
    item: Item,
    pub label: &'static str,
}

impl Key {
    // 标题便于阅读，查找时同时接受反射容器名和 Animator 页签名。
    pub fn matches(&self, terms: &[&str]) -> bool {
        let fields = match &self.item {
            Item::Layer => "layers",
            Item::Parameter(_) => "parameters",
            Item::State(_) => "machine states",
            Item::Transition(..) => "machine transitions edges",
        };
        let layers = if self.layer.is_some() { "layers" } else { "" };
        let text = format!("{} {} {fields} {layers}", self.title(), self.label).to_lowercase();
        terms.iter().all(|s| text.contains(s))
    }

    pub fn title(&self) -> String {
        let prefix = self
            .layer
            .as_ref()
            .map_or_else(|| "Base Layer".into(), |s| format!("Layer {s}"));
        match &self.item {
            Item::Layer => prefix,
            Item::Parameter(key) => format!("{prefix}    {key}"),
            Item::State(name) => format!("{prefix}    State {name}"),
            Item::Transition(from, to, when) => {
                let from = from
                    .as_ref()
                    .map_or_else(|| "Any state".into(), |s| format!("State {s}"));
                let test = when
                    .as_ref()
                    .map_or_else(|| "Always".into(), |(op, param)| format!("{param} {op}"));
                format!("{prefix}    {from} → {to}    {test}")
            }
        }
    }
}

pub(super) type Locations = BTreeMap<Key, Result<String, &'static str>>;

struct Collector<'a> {
    layer: Option<&'a str>,
    invalid: Option<&'static str>,
    rows: &'a mut Locations,
}

impl Collector<'_> {
    fn add(&mut self, item: Item, label: &'static str, path: String, reason: Option<&'static str>) {
        let key = Key {
            layer: self.layer.map(str::to_owned),
            item,
            label,
        };
        self.rows
            .entry(key)
            .and_modify(|slot| *slot = Err("Ambiguous target"))
            .or_insert(match self.invalid.or(reason) {
                Some(why) => Err(why),
                None => Ok(path),
            });
    }

    fn parameters(&mut self, prefix: &str, parameters: &BTreeMap<String, f32>) {
        for key in parameters.keys() {
            let path = format!("{prefix}parameters{}", FieldPath::key_segment(key));
            self.add(
                Item::Parameter(key.clone()),
                "Parameter",
                path,
                key.trim().is_empty().then_some("Unnamed parameter"),
            );
        }
    }

    fn machine(&mut self, prefix: &str, m: &StateMachine, parameters: &BTreeMap<String, f32>) {
        let duplicates = duplicates(m.states.iter().map(|s| s.name.as_str()));
        let valid = |name: &str| {
            !name.trim().is_empty() && !duplicates.contains(name) && m.state_def(name).is_some()
        };
        for (i, s) in m.states.iter().enumerate() {
            let item = Item::State(s.name.clone());
            let invalid = (!valid(&s.name)).then_some("Check state names");
            let path = format!("{prefix}.states[{i}]");
            self.add(item.clone(), "Speed", format!("{path}.speed"), invalid);
            self.add(item, "Loop", format!("{path}.looping"), invalid);
        }
        for (i, t) in m.transitions.iter().enumerate() {
            let condition = t.when.as_ref().map(|c| match c {
                TransitionCondition::AtLeast { parameter, .. } => ("at least", parameter.clone()),
                TransitionCondition::Below { parameter, .. } => ("below", parameter.clone()),
            });
            let invalid = if !valid(&t.to) || t.from.as_deref().is_some_and(|s| !valid(s)) {
                Some("Check transition states")
            } else if condition
                .as_ref()
                .is_some_and(|(_, p)| p.trim().is_empty() || !parameters.contains_key(p))
            {
                Some("Check the parameter")
            } else {
                None
            };
            let item = Item::Transition(t.from.clone(), t.to.clone(), condition);
            let path = format!("{prefix}.transitions[{i}]");
            self.add(
                item.clone(),
                "Duration (s)",
                format!("{path}.duration"),
                invalid,
            );
            if let Some(test) = &t.when {
                let variant = match test {
                    TransitionCondition::AtLeast { .. } => "AtLeast",
                    TransitionCondition::Below { .. } => "Below",
                };
                self.add(
                    item,
                    "Threshold",
                    format!("{path}.when.{variant}.value"),
                    invalid,
                );
            }
        }
    }
}

fn duplicates<'a>(names: impl Iterator<Item = &'a str>) -> BTreeSet<&'a str> {
    let mut seen = BTreeSet::new();
    names.filter(|&n| !seen.insert(n)).collect()
}

pub(super) fn collect(world: &World, id: EntityId, component: u32) -> Option<Locations> {
    let entity = world.key(id)?;
    let mut rows = Locations::new();
    if component == AnimationState::ID.0 {
        let state = world.get::<AnimationState>(entity)?;
        let mut c = Collector {
            layer: None,
            invalid: None,
            rows: &mut rows,
        };
        c.parameters("", &state.parameters);
        c.machine("machine", &state.machine, &state.parameters);
    } else if component == AnimationLayers::ID.0 {
        let stack = &world.get::<AnimationLayers>(entity)?.layers;
        let repeated = duplicates(stack.iter().map(|l| l.name.as_str()));
        for (i, l) in stack.iter().enumerate() {
            let mut c = Collector {
                layer: Some(&l.name),
                invalid: (l.name.trim().is_empty() || repeated.contains(l.name.as_str()))
                    .then_some("Check layer names"),
                rows: &mut rows,
            };
            let prefix = format!("layers[{i}].");
            c.add(Item::Layer, "Weight", format!("{prefix}weight"), None);
            if let Some(m) = l.usable_machine() {
                c.add(
                    Item::Layer,
                    "Fade time (s)",
                    format!("{prefix}fade_time"),
                    None,
                );
                c.parameters(&prefix, &l.parameters);
                c.machine(&format!("{prefix}machine.Enabled"), m, &l.parameters);
            } else {
                c.add(Item::Layer, "Speed", format!("{prefix}speed"), None);
                c.add(Item::Layer, "Loop", format!("{prefix}looping"), None);
            }
        }
    } else {
        return None;
    }
    Some(rows)
}
