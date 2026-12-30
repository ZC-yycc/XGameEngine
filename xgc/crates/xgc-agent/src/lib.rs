//! XGC Agent 协议最小集：一行一条 JSON-RPC 2.0，stdin/stdout。
//!
//! `engine.describe` 从方法目录公开协议能力。会话持有内存世界，编辑与快照
//! 共用 `Command` / `WorldData` 的序列化格式。

#![deny(unsafe_code)]

use std::collections::HashMap;

use serde_json::{json, Value as Json};
use xgc_host::native::NativePluginTrust;
use xgc_reflect::{ComponentId, FieldPath, Registry};
use xgc_store::ProjectSession;
use xgc_world::{Applied, Command, Journal, Plan, TransformIntent, World, WorldSnapshot};

mod edit_apply;
mod explain;
mod mcp;
mod methods;
mod prefab_apply;
mod project_authoring;
mod query;
mod schemas;
mod script_check;
mod sim_run;
mod snapshot;

#[cfg(test)]
mod container_tests;

pub use mcp::Mcp;
use query::{
    axis_index, omit_entity_defaults, projected_columns, projected_rows, ColumnFormat, FieldRef,
    Filter, FilterOp, Projection, QueryEpoch, QUERY_DEFAULT_LIMIT, QUERY_MAX_LIMIT,
};

pub const PROTOCOL: &str = "xgc.agent/1";

pub struct Agent<'trust> {
    native_preview: Option<sim_run::NativePreview<'trust>>,
    world: World,
    query_epoch: QueryEpoch,
    registry: Registry,
    plans: HashMap<u64, edit_apply::PendingPlan>,
    applied: HashMap<u64, Applied>,
    apply_receipts: HashMap<String, edit_apply::ApplyReceipt>,
    journal: Journal,
    base: WorldSnapshot,
    base_record: usize,
    document: Option<project_authoring::SceneDocument>,
    next_plan: u64,
    recorded_preview: Option<sim_run::RecordedPreview>,
    next_trace: u64,
}

impl Default for Agent<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'trust> Agent<'trust> {
    pub fn new() -> Self {
        let registry = xgc_world::builtin_registry();
        let world = World::new();
        let base = world.snapshot();
        Self {
            native_preview: None,
            world,
            query_epoch: QueryEpoch::new(),
            registry,
            plans: HashMap::new(),
            applied: HashMap::new(),
            apply_receipts: HashMap::new(),
            journal: Journal::new(),
            base,
            base_record: 0,
            document: None,
            next_plan: 0,
            recorded_preview: None,
            next_trace: 0,
        }
    }

    /// 把预览授权限定在启动者选定的规范项目清单。不得用 RPC 提供的项目配置此入口。
    pub fn with_native_preview(
        mut self,
        project: &ProjectSession,
        trust: NativePluginTrust<'trust>,
    ) -> Self {
        self.native_preview = Some(sim_run::NativePreview::new(project, trust));
        self
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    fn call(&mut self, method: &str, params: &Json) -> Result<Json, String> {
        methods::by_name(method)
            .ok_or_else(|| format!("未知方法：{method}"))?
            .call(self, params)
    }

    /// 处理一行；通知（无 id）返回 None。
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        let request: Json = match serde_json::from_str(line) {
            Ok(request) => request,
            Err(err) => {
                return Some(error_response(Json::Null, format!("JSON 解析失败：{err}")));
            }
        };
        let id = request.get("id").cloned();
        let method = request
            .get("method")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        let params = request.get("params").cloned().unwrap_or(Json::Null);

        let result = self.call(&method, &params);
        let id = id?;
        Some(match result {
            Ok(value) => {
                let mut response = json!({"jsonrpc": "2.0", "id": id});
                response["result"] = value;
                response.to_string()
            }
            Err(message) => error_response(id, message),
        })
    }

    fn describe(&self) -> Result<Json, String> {
        Ok(json!({
            "engine": "xgc",
            "protocol": PROTOCOL,
            "version": env!("CARGO_PKG_VERSION"),
            "components": self.registry.schema(),
            "commands": [
                "set_field",
                "add_component",
                "remove_component",
                "spawn",
                "despawn"
            ],
            "methods": methods::METHODS.iter().map(|method| method.name).collect::<Vec<_>>(),
            "method_details": methods::METHODS.iter().map(methods::Method::describe).collect::<Vec<_>>(),
            "world": {
                "revision": self.world.revision(),
                "entities": self.world.len(),
            },
            "capabilities": {
                "render": ["camera", "depth", "instancing", "glb", "lod"],
                "sim": xgc_sim::default_system_names(),
                "migration": [],
                "agent": ["query", "plan", "apply", "revert", "save_load"],
            },
            "limits": {"query_default": QUERY_DEFAULT_LIMIT, "query_max": QUERY_MAX_LIMIT},
        }))
    }

    fn query(&self, params: &Json) -> Result<Json, String> {
        let offset = params.get("offset").and_then(Json::as_u64).unwrap_or(0) as usize;
        let limit = params
            .get("limit")
            .and_then(Json::as_u64)
            .unwrap_or(QUERY_DEFAULT_LIMIT)
            .min(QUERY_MAX_LIMIT) as usize;
        let component = match params.get("component").and_then(Json::as_str) {
            Some(name) => Some(
                self.registry
                    .by_name(name)
                    .ok_or_else(|| format!("未知组件：{name}"))?
                    .id,
            ),
            None => None,
        };
        let select = self.parse_select(params)?;
        let include_defaults = params
            .get("include_defaults")
            .filter(|value| !value.is_null())
            .map(|value| value.as_bool().ok_or("include_defaults 必须是布尔值"))
            .transpose()?
            .unwrap_or(true);
        let defaults = (!include_defaults).then_some(&self.registry);
        let format = match params.get("format").filter(|value| !value.is_null()) {
            None => None,
            Some(value) => match value.as_str() {
                Some("rows") => None,
                Some("columns" | "compact") if select.is_none() => {
                    return Err("列式查询需要 select".into());
                }
                Some("columns") => Some(ColumnFormat::Plain),
                Some("compact") => Some(ColumnFormat::Compact),
                _ => return Err("format 只接受 rows、columns 或 compact".into()),
            },
        };
        let filter = self.parse_filter(params)?;
        let revision = self.world.revision();
        let after = params
            .get("cursor")
            .filter(|value| !value.is_null())
            .map(|value| self.query_epoch.resume(revision, value))
            .transpose()?;

        // 总量与偏移沿用精确计数，先只收集匹配的 ID。完整实体和投影值都到分页后才读取。
        let mut ids: Vec<_> = self
            .world
            .entity_ids(component.map(ComponentId))
            .filter(|&id| {
                filter
                    .as_ref()
                    .is_none_or(|filter| filter.matches(&self.world, id))
            })
            .collect();
        ids.sort_unstable();
        let total = ids.len();
        let start = after.map_or_else(
            || offset.min(total),
            |last| ids.partition_point(|&id| id <= last),
        );
        let end = start.saturating_add(limit).min(total);
        let page = &ids[start..end];
        let next_offset = (end < total).then_some(end);
        let next_cursor = next_offset.and_then(|_| {
            page.last()
                .copied()
                .or(after)
                .map(|last| self.query_epoch.cursor(revision, last))
        });
        let mut result = json!({
            "revision": revision,
            "total": total,
            "offset": start,
            "next_offset": next_offset,
            "next_cursor": next_cursor,
        });
        if let Some(fields) = select {
            let projections: Vec<_> = fields
                .iter()
                .map(|field| Projection::new(field, defaults))
                .collect();
            if let Some(format) = format {
                let (columns, rows) =
                    projected_columns(&self.world, page, &projections, !include_defaults, format);
                result["columns"] = columns;
                result["rows"] = rows;
            } else {
                result["rows"] = projected_rows(&self.world, page, &projections);
            }
        } else {
            let mut entities: Vec<_> = page
                .iter()
                .filter_map(|&id| self.world.entity_data(id))
                .collect();
            if let Some(registry) = defaults {
                for entity in &mut entities {
                    omit_entity_defaults(entity, registry);
                }
            }
            result["entities"] = json!(entities);
        }
        Ok(result)
    }

    fn parse_select(&self, params: &Json) -> Result<Option<Vec<FieldRef>>, String> {
        let Some(select) = params.get("select") else {
            return Ok(None);
        };
        if select.is_null() {
            return Ok(None);
        }
        let items = select
            .as_array()
            .ok_or_else(|| "select 必须是字符串数组".to_string())?;
        let mut fields = Vec::with_capacity(items.len());
        for item in items {
            let path = item
                .as_str()
                .ok_or_else(|| "select 的条目必须是字符串".to_string())?;
            fields.push(self.resolve_field(path)?);
        }
        Ok(Some(fields))
    }

    fn parse_filter(&self, params: &Json) -> Result<Option<Filter>, String> {
        let Some(filter) = params.get("filter") else {
            return Ok(None);
        };
        if filter.is_null() {
            return Ok(None);
        }
        let path = filter
            .get("path")
            .and_then(Json::as_str)
            .ok_or_else(|| "filter.path 必须是字符串".to_string())?;
        let path = self.resolve_field(path)?;
        let op = match filter
            .get("op")
            .and_then(Json::as_str)
            .ok_or_else(|| "filter.op 必须是字符串".to_string())?
        {
            "eq" => FilterOp::Eq,
            "ne" => FilterOp::Ne,
            "lt" => FilterOp::Lt,
            "le" => FilterOp::Le,
            "gt" => FilterOp::Gt,
            "ge" => FilterOp::Ge,
            other => return Err(format!("未知过滤操作：{other}")),
        };
        let axis = match filter.get("axis").and_then(Json::as_str) {
            Some(axis) => Some(axis_index(axis)?),
            None => None,
        };
        let value = filter
            .get("value")
            .cloned()
            .ok_or_else(|| "filter.value 缺失".to_string())?;
        Ok(Some(Filter {
            path,
            axis,
            op,
            value,
        }))
    }

    fn resolve_field(&self, path: &str) -> Result<FieldRef, String> {
        let (component, field) = path
            .split_once(':')
            .ok_or_else(|| format!("字段路径必须是 组件:字段：{path}"))?;
        let schema = self
            .registry
            .by_name(component)
            .ok_or_else(|| format!("未知组件：{component}"))?;
        let field = FieldPath::parse(field)?;
        let root = schema
            .fields
            .iter()
            .find(|item| item.name == field.root())
            .ok_or_else(|| format!("组件 {component} 没有字段 {}", field.root()))?;
        let schema_field = field.schema(root)?;
        Ok(FieldRef {
            component: ComponentId(schema.id),
            label: path.to_string(),
            ty: schema_field.ty.clone(),
            path: field,
        })
    }

    fn get(&self, params: &Json) -> Result<Json, String> {
        let id = required_u64(params, "id")?;
        let entity = self.world.entity_data(xgc_base::EntityId::from_raw(id));
        Ok(json!({"entity": entity}))
    }

    fn replay(&mut self) -> Result<Json, String> {
        // 重放先恢复基准再执行事务，失败也可能已经换过当前世界。
        self.query_epoch = QueryEpoch::new();
        let hash = self
            .journal
            .replay_from(&mut self.world, &self.base, self.base_record)
            .map_err(|err| format!("重放失败：{err}"))?;
        self.applied.clear();
        Ok(json!({
            "revision": self.world.revision(),
            "hash": hash,
            "records": self.journal.len(),
            "entities": self.world.len(),
        }))
    }

    fn history(&self) -> Result<Json, String> {
        Ok(json!({
            "records": self.journal.records(),
            "count": self.journal.len(),
            "next_tx": self.journal.records().last().map_or(0, |record| record.tx_id + 1),
        }))
    }

    fn diagnostics(&self) -> Result<Json, String> {
        let codes: Vec<Json> = xgc_base::diagnostic_catalog()
            .iter()
            .map(|code| json!({"code": code.code, "summary": code.summary}))
            .collect();
        Ok(json!({"codes": codes}))
    }

    fn digest(&self) -> Result<Json, String> {
        Ok(json!({
            "revision": self.world.revision(),
            "entities": self.world.len(),
            "state_hash": format!("{:016x}", self.world.state_hash()),
        }))
    }

    fn stats(&self) -> Result<Json, String> {
        let data = self.world.world_data();
        let mut counts: HashMap<u32, usize> = HashMap::new();
        for entity in &data.entities {
            for component in &entity.components {
                *counts.entry(component.component.0).or_default() += 1;
            }
        }
        let mut components: Vec<_> = counts
            .into_iter()
            .map(|(id, count)| {
                let name = self
                    .registry
                    .get(xgc_reflect::ComponentId(id))
                    .map(|schema| schema.name.clone())
                    .unwrap_or_else(|| format!("unknown:{id}"));
                json!({"id": id, "component": name, "count": count})
            })
            .collect();
        components.sort_by_key(|row| row["id"].as_u64());
        Ok(json!({
            "revision": data.revision,
            "entities": data.entities.len(),
            "components": components,
        }))
    }

    fn validate(&self) -> Result<Json, String> {
        let diagnostics = self.world.validate(&self.registry);
        Ok(json!({
            "valid": diagnostics.is_empty(),
            "diagnostics": diagnostics.iter().map(|diagnostic| json!({
                "code": diagnostic.code,
                "severity": diagnostic.severity.to_string(),
                "subject": diagnostic.subject.to_string(),
                "message": diagnostic.message,
            })).collect::<Vec<_>>(),
        }))
    }

    fn plan(&mut self, params: &Json) -> Result<Json, String> {
        let commands = params
            .get("commands")
            .cloned()
            .ok_or_else(|| "缺少 commands".to_string())?;
        let commands: Vec<Command> =
            serde_json::from_value(commands).map_err(|err| format!("命令解析失败：{err}"))?;
        if let Some(invocation) = params.get("invoke").filter(|v| !v.is_null()) {
            if !commands.is_empty() || params.get("transform").is_some_and(|v| !v.is_null()) {
                return Err("invoke 不能与 commands 或 transform 混用".into());
            }
            let object = invocation.as_object().ok_or("invoke 必须是对象")?;
            if object
                .keys()
                .any(|k| !matches!(k.as_str(), "entity" | "component" | "method" | "args"))
            {
                return Err("invoke 含未知参数".into());
            }
            let entity = xgc_base::EntityId::from_raw(required_u64(invocation, "entity")?);
            let component = invocation["component"]
                .as_str()
                .and_then(|s| self.registry.by_name(s))
                .ok_or("未知组件")?;
            let method = invocation["method"].as_str().ok_or("缺少方法名")?;
            let args: Vec<xgc_world::Value> =
                serde_json::from_value(invocation["args"].clone()).map_err(|e| e.to_string())?;
            let call = self.world.plan_method(
                entity,
                ComponentId(component.id),
                method,
                &args,
                xgc_world::MethodAccess::Agent,
            )?;
            let plan = self.world.plan(call.commands);
            let mut response = if plan.is_empty() {
                self.plan_preview(&plan, None)
            } else {
                self.store_plan(plan)
            };
            response["result"] = json!(call.result);
            return Ok(response);
        }
        // 变换入口和编辑器视口 / Inspector 共用 `xgc_world::plan_transform`：父链与子树
        // 全局变换重算只有这一份实现，三入口才可能落出逐字节相同的计划与场景文件。
        // 变换必须是一个独立事务，不能和 commands 混在同一份计划里。
        if let Some(transform) = params.get("transform").filter(|value| !value.is_null()) {
            if !commands.is_empty() {
                return Err(
                    "transform 与 commands 不能同时提供：变换使用独立的计划与事务".to_string(),
                );
            }
            let intent = parse_transform_intent(transform)?;
            let commands = xgc_world::plan_transform(&self.world, &intent)?;
            return Ok(self.store_plan(self.world.plan(commands)));
        }
        Ok(self.store_plan(self.world.plan(commands)))
    }

    fn store_plan(&mut self, plan: Plan) -> Json {
        let response = self.plan_preview(&plan, Some(self.next_plan));
        self.enqueue(edit_apply::PendingPlan::World(plan));
        response
    }

    fn enqueue(&mut self, plan: edit_apply::PendingPlan) -> u64 {
        let plan_id = self.next_plan;
        self.next_plan += 1;
        self.plans.insert(plan_id, plan);
        plan_id
    }

    fn plan_preview(&self, plan: &Plan, plan_id: Option<u64>) -> Json {
        let diagnostics: Vec<_> = plan
            .diagnostics
            .iter()
            .map(|diagnostic| {
                json!({
                    "code": diagnostic.code,
                    "severity": diagnostic.severity.to_string(),
                    "subject": diagnostic.subject.to_string(),
                    "message": diagnostic.message,
                })
            })
            .collect();
        let preview: Vec<_> = plan
            .commands
            .iter()
            .zip(self.world.preview_fields(plan))
            .map(|(command,diff)| match command {
                Command::SetField {
                    entity,
                    component,
                    field,
                    ..
                } => {
                    let mut row=json!({
                    "kind": "set_field",
                    "entity": entity.to_string(),
                    "component": component.0,
                    "field": field,
                    "before": diff.as_ref().map(|d|&d.before),
                    "after": diff.as_ref().map(|d|&d.after),
                    });
                    if let Some(linked)=diff.and_then(|d|d.linked){
                        row["linked"]=json!(linked);
                    }
                    row
                },
                Command::AddComponent { entity, component } => json!({
                    "kind": "add_component",
                    "entity": entity.to_string(),
                    "component": component.component.0,
                    "fields": component.fields,
                }),
                Command::RemoveComponent { entity, component } => json!({
                    "kind": "remove_component",
                    "entity": entity.to_string(),
                    "component": component.0,
                }),
                Command::Spawn { data } => json!({
                    "kind": "spawn",
                    "entity": data.id.to_string(),
                    "components": data.components.iter().map(|component| component.component.0).collect::<Vec<_>>(),
                }),
                Command::Replace { data } => json!({
                    "kind": "replace",
                    "entity": data.id.to_string(),
                    "components": data.components.iter().map(|component| component.component.0).collect::<Vec<_>>(),
                }),
                Command::Despawn { entity } => json!({
                    "kind": "despawn",
                    "entity": entity.to_string(),
                    "components": self.world.entity_data(*entity)
                        .map(|data| data.components.iter().map(|component| component.component.0).collect::<Vec<_>>())
                        .unwrap_or_default(),
                }),
            })
            .collect();
        let undoable = plan.is_valid() && !plan.is_empty();
        let claim = undoable
            && self.project_scene().is_some()
            && plan
                .commands
                .iter()
                .any(|c| matches!(c, Command::Spawn { .. }));
        json!({
            "plan_id": plan_id,
            "writes":{
                "scene":false,"project":claim,"undoable":undoable,"ids_reserved":claim,
                "save_target":self.document.as_ref().map(|d|d.baseline().0.to_string_lossy())
            },
            "base_revision": plan.base_revision,
            "valid": plan.is_valid(),
            "commands": plan.len(),
            "diagnostics": diagnostics,
            "preview": preview,
        })
    }

    fn undo(&mut self) -> Result<Json, String> {
        let tx_id = self
            .applied
            .keys()
            .copied()
            .max()
            .ok_or_else(|| "没有可撤销的事务".to_string())?;
        self.revert_transaction(tx_id, "撤销失败")
    }

    fn revert(&mut self, params: &Json) -> Result<Json, String> {
        let tx_id = required_u64(params, "tx_id")?;
        self.revert_transaction(tx_id, "回滚失败")
    }

    fn revert_transaction(&mut self, tx_id: u64, error_prefix: &str) -> Result<Json, String> {
        let applied = self
            .applied
            .get(&tx_id)
            .ok_or_else(|| format!("未知 tx_id：{tx_id}"))?;
        let revision = self
            .world
            .revert_logged(applied, &mut self.journal)
            .map_err(|diagnostics| format!("{error_prefix}：{diagnostics:?}"))?;
        self.applied.remove(&tx_id);
        Ok(json!({"tx_id": tx_id, "revision": revision}))
    }
}

fn required_str<'a>(params: &'a Json, key: &str) -> Result<&'a str, String> {
    params
        .get(key)
        .and_then(Json::as_str)
        .ok_or_else(|| format!("缺少字符串参数 {key}"))
}

fn required_u64(params: &Json, key: &str) -> Result<u64, String> {
    match params.get(key) {
        Some(Json::Number(number)) => number
            .as_u64()
            .ok_or_else(|| format!("参数 {key} 必须是非负整数")),
        Some(Json::String(text)) => text
            .parse::<u64>()
            .map_err(|err| format!("参数 {key} 不是十进制 u64：{err}")),
        _ => Err(format!("缺少整数参数 {key}")),
    }
}

fn finite_float(value: &Json, name: &str) -> Result<f32, String> {
    let max = f64::from(f32::MAX);
    value
        .as_f64()
        .filter(|number| (-max..=max).contains(number))
        .map(|number| number as f32)
        .ok_or_else(|| format!("{name} 必须是有限的 f32 数值"))
}

fn finite_vec3(value: &Json, name: &str) -> Result<[f32; 3], String> {
    let Some([x, y, z]) = value.as_array().map(Vec::as_slice) else {
        return Err(format!("{name} 必须包含三个坐标"));
    };
    Ok([
        finite_float(x, name)?,
        finite_float(y, name)?,
        finite_float(z, name)?,
    ])
}

fn finite_quat(value: &Json, name: &str) -> Result<[f32; 4], String> {
    let Some([x, y, z, w]) = value.as_array().map(Vec::as_slice) else {
        return Err(format!("{name} 必须包含四个分量"));
    };
    Ok([
        finite_float(x, name)?,
        finite_float(y, name)?,
        finite_float(z, name)?,
        finite_float(w, name)?,
    ])
}

/// `edit.plan` 的可选 `transform` 意图解析；欧拉角只在协议边界用 `xgc_script` 的唯一
/// `YXZ` 换算（`euler_to_quat`）变成局部四元数，世界层不重复实现欧拉换算。
fn parse_transform_intent(value: &Json) -> Result<TransformIntent, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "transform 必须是对象".to_string())?;
    for key in object.keys() {
        if !matches!(
            key.as_str(),
            "entity"
                | "position"
                | "local_position"
                | "rotation"
                | "euler_degrees"
                | "rotate"
                | "scale"
        ) {
            return Err(format!("transform 含未知字段：{key}"));
        }
    }
    let present = |key: &str| object.get(key).is_some_and(|value| !value.is_null());
    // 互斥字段在解析层就拒绝，避免「后者覆盖前者」被误当成一次合法变换。
    if present("position") && present("local_position") {
        return Err("transform 的 position 与 local_position 不能同时提供".to_string());
    }
    let rotations = ["rotation", "euler_degrees", "rotate"]
        .into_iter()
        .filter(|key| present(key))
        .count();
    if rotations > 1 {
        return Err("transform 的 rotation / euler_degrees / rotate 只能提供一个".to_string());
    }
    let entity = xgc_base::EntityId::from_raw(required_u64(value, "entity")?);
    let mut intent = TransformIntent::new(entity);
    let mut has_field = false;
    if let Some(position) = object.get("position").filter(|v| !v.is_null()) {
        intent = intent.position(finite_vec3(position, "transform.position")?);
        has_field = true;
    }
    if let Some(local) = object.get("local_position").filter(|v| !v.is_null()) {
        intent = intent.local_position(finite_vec3(local, "transform.local_position")?);
        has_field = true;
    }
    if let Some(rotation) = object.get("rotation").filter(|v| !v.is_null()) {
        intent = intent.rotation(finite_quat(rotation, "transform.rotation")?);
        has_field = true;
    }
    if let Some(euler) = object.get("euler_degrees").filter(|v| !v.is_null()) {
        let degrees = finite_vec3(euler, "transform.euler_degrees")?;
        intent = intent.rotation(xgc_script::euler_to_quat(degrees));
        has_field = true;
    }
    if let Some(rotate) = object.get("rotate").filter(|v| !v.is_null()) {
        let rotate = rotate
            .as_object()
            .ok_or_else(|| "transform.rotate 必须是 {axis, degrees} 对象".to_string())?;
        for key in rotate.keys() {
            if !matches!(key.as_str(), "axis" | "degrees") {
                return Err(format!("transform.rotate 含未知字段：{key}"));
            }
        }
        let axis = finite_vec3(
            rotate
                .get("axis")
                .ok_or_else(|| "transform.rotate 缺少 axis".to_string())?,
            "transform.rotate.axis",
        )?;
        let degrees = finite_float(
            rotate
                .get("degrees")
                .ok_or_else(|| "transform.rotate 缺少 degrees".to_string())?,
            "transform.rotate.degrees",
        )?;
        intent = intent.rotate(axis, degrees);
        has_field = true;
    }
    if let Some(scale) = object.get("scale").filter(|v| !v.is_null()) {
        intent = intent.scale(finite_vec3(scale, "transform.scale")?);
        has_field = true;
    }
    if !has_field {
        return Err(
            "transform 至少需要 position / local_position / rotation / euler_degrees / rotate / scale 之一"
                .to_string(),
        );
    }
    Ok(intent)
}

fn error_response(id: Json, message: String) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": -32000, "message": message},
    })
    .to_string()
}
