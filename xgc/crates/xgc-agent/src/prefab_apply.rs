//! 预制体 Apply 的协议入口。预览与提交之间不持锁，提交复核草稿和磁盘基准。

use std::collections::BTreeSet;

use serde_json::{json, Value as Json};
use xgc_base::EntityId;
use xgc_host::prefab::{PrefabApply, PrefabChange};
use xgc_world::{Applied, Command, EntityData, World};

use crate::{edit_apply::PendingPlan, required_u64, Agent, QueryEpoch};

fn change_json(change: &PrefabChange) -> Json {
    match change {
        PrefabChange::Member {
            source_id,
            name,
            parent,
            added,
        } => json!({
            "kind": if *added { "add_member" } else { "remove_member" },
            "source_id": source_id.to_string(), "name": name,
            "parent": parent.map(|id| id.to_string()),
        }),
        PrefabChange::Component {
            source_id,
            component,
            fields,
            added,
        } => json!({
            "kind": if *added { "add_component" } else { "remove_component" },
            "source_id": source_id.to_string(), "component": component, "fields": fields,
        }),
        PrefabChange::Field {
            source_id,
            component,
            path,
            before,
            after,
        } => json!({
            "kind": "set_field", "source_id": source_id.to_string(),
            "component": component, "path": path, "before": before, "after": after,
        }),
    }
}

impl Agent<'_> {
    pub(super) fn plan_prefab_apply(&mut self, params: &Json) -> Result<Json, String> {
        let entity = EntityId::from_raw(required_u64(params, "entity")?);
        let document = self.document.as_ref().ok_or("请先加载场景文件")?;
        let (path, bytes) = document.baseline();
        let binding = document.project();
        let plan = PrefabApply::prepare(
            binding.map(|scene| &scene.session),
            binding.map(|scene| scene.scene.as_str()),
            path,
            bytes,
            &self.world,
            entity,
        )?;
        let preview = json!({
            "kind": "prefab_apply", "entity": entity.to_string(),
            "source": plan.source(), "members": plan.members(),
            "asset": plan.asset(), "variant": plan.is_variant(),
            "changes": plan.changes().iter().map(change_json).collect::<Vec<_>>(),
            "writes_manifest": plan.writes_manifest(),
            "scene_writes": plan.scene_writes().map(|(scene, ids)| json!({
                "scene": scene, "entities": ids.iter().map(EntityId::to_string).collect::<Vec<_>>()
            })).collect::<Vec<_>>(),
            "added_source": plan.added_source().map(|id| id.to_string()),
            "last_added_source": plan.last_added_source().map(|id| id.to_string()),
            "removed_sources": plan.removed_sources().iter().map(EntityId::to_string).collect::<Vec<_>>(),
        });
        // 与工作窗口共用同一份预检，保留差异供作者定位冲突。
        let diagnostics:Vec<_> = plan.blocked_variant().map(|(file,error)| json!({
            "code": xgc_base::diagnostics::EDIT_APPLY_FAILED,
            "severity": xgc_base::Severity::Error.to_string(),
            "subject": entity.to_string(),
            "message": format!("依赖变体 {} 无法解析：{error}",file.to_string_lossy().replace('\\',"/")),
        })).into_iter().collect();
        let id = self.enqueue(PendingPlan::Prefab(Box::new(plan)));
        Ok(json!({
            "valid": diagnostics.is_empty(), "diagnostics": diagnostics, "commands": 1, "plan_id": id,
            "base_revision": self.world.revision(), "preview": [preview],
        }))
    }

    pub(super) fn apply_prefab(&mut self, plan: PrefabApply) -> Result<Json, String> {
        let document = self.document.as_mut().ok_or("请先加载场景文件")?;
        let source = plan.source().to_owned();
        let deleting = !plan.removed_sources().is_empty();
        let mut history = Vec::new();
        if deleting {
            for (&tx, applied) in &self.applied {
                if applied.revision == self.world.revision() && !applied.inverse.is_empty() {
                    history.push(UndoRows::capture(tx, applied, &self.world)?);
                }
            }
        }
        let mut rows: Vec<_> = history
            .iter_mut()
            .map(|undo| undo.rows.as_mut_slice())
            .collect();
        let result = plan.commit(
            document.project().map(|scene| &scene.session),
            &self.world,
            &mut rows,
        )?;
        document.set_baseline(result.scene_bytes);
        if deleting {
            // 即使当前只剩一个实例，之前预览的整树还原也可能把已删除的来源写回。
            self.plans.clear();
        }
        if let Some(world) = result.world {
            self.world = world;
            if deleting {
                // 其他实例的来源也已解除，但修订号按约定保留。旧游标与待提交计划不能跨过这个边界。
                self.base = self.world.snapshot();
                self.base_record = self.journal.len();
                self.query_epoch = QueryEpoch::new();
            }
        }
        for undo in history {
            self.applied.insert(undo.tx, undo.into_applied(&self.world));
        }
        let mut receipt = json!({
            "tx_id": null, "revision": self.world.revision(), "inverse": [],
            "prefab": {"source": source, "members": result.members},
        });
        if let Some((bind, applied)) = result.added {
            // 新来源的磁盘身份已发行。只有草稿上的关联允许由 edit.undo 撤销。
            let tx = self.journal.record(&bind, &applied);
            receipt["tx_id"] = json!(tx);
            receipt["inverse"] = json!(applied.inverse);
            self.applied.insert(tx, applied);
        }
        Ok(receipt)
    }
}

/// 逆命令也可能只写来源字段。删除前把可撤销事务涉及的行还原到编辑前，
/// 与编辑器快照一起走宿主的来源清理，再按实体恢复，避免重新拼出被删来源。
struct UndoRows {
    tx: u64,
    ids: BTreeSet<EntityId>,
    rows: Vec<EntityData>,
}

impl UndoRows {
    fn capture(tx: u64, applied: &Applied, world: &World) -> Result<Self, String> {
        let mut previous = world.empty_with_same_components();
        previous.restore_world_data(&world.world_data())?;
        previous
            .revert(applied)
            .map_err(|err| format!("检查 Apply 撤销历史失败：{err:?}"))?;
        let ids: BTreeSet<_> = applied
            .inverse
            .iter()
            .map(|command| match command {
                Command::Spawn { data } | Command::Replace { data } => data.id,
                Command::SetField { entity, .. }
                | Command::AddComponent { entity, .. }
                | Command::RemoveComponent { entity, .. }
                | Command::Despawn { entity } => *entity,
            })
            .collect();
        let rows = ids
            .iter()
            .filter_map(|&id| previous.entity_data(id))
            .collect();
        Ok(Self { tx, ids, rows })
    }

    fn into_applied(self, world: &World) -> Applied {
        let mut rows = self.rows.into_iter().peekable();
        let mut inverse = Vec::new();
        for id in self.ids {
            let row = rows.next_if(|row| row.id == id);
            match (world.key(id), row) {
                (Some(_), Some(data)) => inverse.push(Command::Replace { data }),
                (None, Some(data)) => inverse.push(Command::Spawn { data }),
                (Some(_), None) => inverse.push(Command::Despawn { entity: id }),
                (None, None) => {}
            }
        }
        Applied {
            revision: world.revision(),
            inverse,
        }
    }
}
