//! 数值按起点的绝对位移步进。按下和点击不复制世界，松手前只向预览提交计划。
use super::{values, Address, EditorState, FieldPath, Id, Inspector, Intent, Subject, Tree, Value};
use crate::properties::{Change, FieldTransaction};
use xgc_world::World;

pub(super) struct Preview {
    id: Id,
    scene: Box<EditorState>,
}

impl Inspector {
    /// 仅供绘制当前编辑视口。选择或修订变化立即使预览失效。
    pub fn view_world<'a>(&'a self, state: &'a EditorState) -> &'a World {
        if let (Some(preview), Subject::Component { target, .. }) =
            (&self.preview, &self.model.subject)
        {
            if target.current(state) && !state.is_playing() {
                return preview.scene.world();
            }
        }
        state.world()
    }

    pub(super) fn scrub(
        &mut self,
        t: &mut Tree,
        state: Option<&EditorState>,
        id: Id,
        at: &Address,
        steps: i32,
    ) -> Result<(), String> {
        let (schema, raw) = self.model.root(at);
        let path = at.parse()?;
        let field = path
            .writable_schema(schema)
            .map_err(|_| "Read-only property.")?;
        let origin = path
            .read(raw)
            .map_err(|_| "Property is no longer available.")?;
        let next = values::change(at, field, origin, &Intent::Step(steps), &self.assets, state)?;
        if &next == origin {
            self.preview = None;
            return self.refresh(t);
        }
        if at.method.is_none() {
            if let Subject::Component { target, component } = &self.model.subject {
                let state = state.ok_or("Open the source scene.")?;
                target.check(state)?;
                if self.preview.as_ref().is_none_or(|p| p.id != id) {
                    let mut scene = Box::new(EditorState::new(state.preview_world()?));
                    scene.select(Some(target.entity));
                    self.preview = Some(Preview { id, scene });
                }
                let draft = &mut self.preview.as_mut().unwrap().scene;
                let tx = FieldTransaction::begin(
                    draft,
                    Some(target.entity),
                    *component,
                    at.path.clone(),
                );
                if let Some((plan, _)) = tx.prepare(draft, Change::Adjust(next.clone()))? {
                    draft.apply_plan(&plan)?;
                }
            }
        }
        // 绝不修改字段快照。释放时仍从起手值计算，消除事件合并和浮点累加造成的漂移。
        let (key, number) = match values::editor(&field.name, field, &next, at.axis, &self.assets)?
        {
            values::Editor::Float(n) => ("number.value", Value::F64(n.value)),
            values::Editor::Line(s) => ("text.value", Value::String(s.value)),
            _ => return Err("Select a numeric field.".into()),
        };
        t.write(id, &FieldPath::parse(key).unwrap(), number)?;
        Ok(())
    }
}
