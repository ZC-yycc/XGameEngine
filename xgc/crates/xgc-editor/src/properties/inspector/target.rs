//! 面板只持有一次选择的反射快照。写入时再向原控件树或项目核对身份与访问权限。
use super::{methods, Address, EditorState, FieldPath, FieldSchema, Id, Tree, Value};
use crate::{
    properties::{components::Target, derived, Change, FieldTransaction},
    FieldRow,
};
use xgc_reflect::{Component, ComponentId, MethodAccess, MethodSchema};
use xgc_world::{Parent, PrefabInstance};

pub(super) enum Subject {
    Control { id: Id, ancestors: Vec<Id> },
    Component { target: Target, component: u32 },
}
pub(super) struct Operation {
    pub schema: MethodSchema,
    pub args: Vec<Value>,
}
pub(super) struct Model {
    pub subject: Subject,
    pub name: String,
    pub rows: Vec<FieldRow>,
    pub methods: Vec<Operation>,
    pub locked: bool,
}

fn operations<'a>(list: impl IntoIterator<Item = &'a MethodSchema>) -> Vec<Operation> {
    list.into_iter()
        .filter(|m| m.allows(MethodAccess::Editor))
        .map(|m| Operation {
            args: methods::defaults(m),
            schema: m.clone(),
        })
        .collect()
}

fn ancestry(t: &Tree, mut id: Id) -> Result<Vec<Id>, String> {
    let mut chain = Vec::new();
    while let Some(parent) = t.parent(id)? {
        chain.push(parent);
        id = parent;
    }
    chain.reverse();
    Ok(chain)
}

impl Model {
    pub fn control(t: &Tree, host: Id, id: Id) -> Result<Self, String> {
        let ancestors = ancestry(t, id)?;
        if host == id || ancestry(t, host)?.contains(&id) {
            return Err("Choose a control outside the inspector host.".into());
        }
        let schema = t.schema(id)?.clone();
        let name = schema.name.clone();
        let value = t.read(
            id,
            &FieldPath::parse(&name).map_err(|_| "Invalid control name.")?,
        )?;
        Ok(Self {
            subject: Subject::Control { id, ancestors },
            name,
            rows: vec![FieldRow { schema, value }],
            methods: operations(t.methods(id)?),
            locked: false,
        })
    }

    pub fn component(state: &EditorState, component: u32) -> Result<Self, String> {
        let entity = state.inspected().ok_or("Select one object.")?;
        let key = state
            .world()
            .key(entity)
            .ok_or("Object no longer exists.")?;
        let locked = state.is_playing()
            || derived(component, |c| state.world().has_component(key, c))
            || matches!(ComponentId(component), Parent::ID | PrefabInstance::ID);
        let row = state
            .inspector()
            .into_iter()
            .find(|r| r.id == component)
            .ok_or("Select an attached component.")?;
        let schema = state
            .component_registry()
            .get(ComponentId(component))
            .ok_or("Unknown component.")?;
        Ok(Self {
            subject: Subject::Component {
                target: Target::capture(state, entity),
                component,
            },
            name: row.name,
            rows: row.fields,
            methods: if locked {
                Vec::new()
            } else {
                operations(&schema.methods)
            },
            locked,
        })
    }

    pub fn root(&self, at: &Address) -> (&FieldSchema, &Value) {
        if let Some(i) = at.method {
            let op = &self.methods[i];
            (&op.schema.parameters[at.root], &op.args[at.root])
        } else {
            let row = &self.rows[at.root];
            (&row.schema, &row.value)
        }
    }

    /// 面板和被检查的控件一起移动时只替换公共容器以上的路径。
    /// 单独换父节点、换代或其它字段变化仍须经过原来的写前校验。
    pub fn follow(&mut self, t: &Tree, host: Id) -> bool {
        let Subject::Control { id, ancestors } = &mut self.subject else {
            return false;
        };
        let mut current = *id;
        if ancestors.iter().rev().all(|&p| {
            let equal = t.parent(current) == Ok(Some(p));
            current = p;
            equal
        }) && current == t.root()
        {
            return false;
        }
        let Ok(path) = ancestry(t, *id) else {
            return false;
        };
        let shared = ancestors
            .iter()
            .rev()
            .zip(path.iter().rev())
            .take_while(|(a, b)| a == b)
            .last();
        let Some((&common, _)) = shared else {
            return false;
        };
        if common != host && !ancestry(t, host).is_ok_and(|chain| chain.contains(&common)) {
            return false;
        }
        *ancestors = path;
        true
    }

    pub fn current(&self, t: &Tree, state: Option<&EditorState>) -> bool {
        match &self.subject {
            Subject::Control { id, ancestors } => {
                ancestry(t, *id).is_ok_and(|a| a == *ancestors)
                    && FieldPath::parse(&self.name)
                        .is_ok_and(|path| t.read(*id, &path).is_ok_and(|v| v == self.rows[0].value))
            }
            Subject::Component { target, .. } => state.is_some_and(|s| target.current(s)),
        }
    }

    pub fn set(
        &mut self,
        t: &mut Tree,
        state: Option<&mut EditorState>,
        at: &Address,
        value: Value,
    ) -> Result<bool, String> {
        let path = at.parse()?;
        let (schema, old) = self.root(at);
        let leaf = path
            .writable_schema(schema)
            .map_err(|_| "Read-only property.")?;
        if self.locked || !value.is_finite() || !leaf.fits(&value) {
            return Err("Check the property type and permissions.".into());
        }
        if path.read(old).ok() == Some(&value) {
            return Ok(false);
        }
        if let Some(i) = at.method {
            let op = &mut self.methods[i];
            if !methods::edit_argument(
                &op.schema.parameters[at.root],
                &mut op.args[at.root],
                &at.path,
                value,
            ) {
                return Err("Check the method argument.".into());
            }
            return Ok(false);
        }
        match &mut self.subject {
            Subject::Control { id, .. } => {
                let changed = t.write(*id, &path, value)?;
                self.rows[0].value = t.read(*id, &FieldPath::parse(&self.name).unwrap())?;
                Ok(changed)
            }
            Subject::Component { target, component } => {
                let state = state.ok_or("Open the source scene.")?;
                target.check(state)?;
                let mut tx = FieldTransaction::begin(
                    state,
                    Some(target.entity),
                    *component,
                    at.path.clone(),
                );
                let changed = tx.commit(state, Change::Adjust(value))? != 0;
                self.reread(state)?;
                Ok(changed)
            }
        }
    }

    fn reread(&mut self, state: &EditorState) -> Result<(), String> {
        let Subject::Component { target, component } = &mut self.subject else {
            unreachable!()
        };
        *target = Target::capture(state, target.entity);
        // 一次编辑可连带修改同组件的其他属性，如材质覆盖标记。
        for field in &mut self.rows {
            field.value = state
                .world()
                .get_field(target.entity, ComponentId(*component), &field.schema.name)
                .ok_or("Reopen the changed component.")?;
        }
        Ok(())
    }

    pub fn call(
        &mut self,
        t: &mut Tree,
        state: Option<&mut EditorState>,
        index: usize,
    ) -> Result<(bool, Option<Value>), String> {
        let op = &self.methods[index];
        let name = &op.schema.name;
        op.schema.check(MethodAccess::Editor, &op.args)?;
        if self.locked {
            return Err("Read-only target.".into());
        }
        match &self.subject {
            Subject::Control { id, .. } => {
                let result = t.invoke(*id, name, &op.args)?;
                let fresh = t.read(*id, &FieldPath::parse(&self.name).unwrap())?;
                let changed = fresh != self.rows[0].value;
                self.rows[0].value = fresh;
                Ok((changed, result))
            }
            Subject::Component { target, component } => {
                let state = state.ok_or("Open the source scene.")?;
                let before = state.world().revision();
                let result = target.invoke(state, *component, name, &op.args)?;
                self.reread(state)?;
                Ok((before != state.world().revision(), result))
            }
        }
    }
}
