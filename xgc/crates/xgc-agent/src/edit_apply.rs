//! 编辑提交和同一会话内的幂等回执。

use serde_json::{json, Value as Json};
use xgc_base::diagnostics::EDIT_REVISION_CONFLICT;
use xgc_host::prefab::PrefabApply;
use xgc_world::{Plan, TxRecord};

use crate::{required_u64, Agent};

pub(super) enum PendingPlan {
    World(Plan),
    Field(Box<crate::project_authoring::FieldRevert>),
    Prefab(Box<PrefabApply>),
}

pub(super) struct ApplyReceipt {
    plan_id: u64,
    result: Commit,
}

// 日志只追加。纯资产写入没有世界事务，两个入口均不复制普通事务的逆命令。
enum Commit {
    World(usize),
    Prefab(Json),
}

impl Commit {
    fn receipt(&self, agent: &Agent<'_>) -> Json {
        match self {
            Self::World(index) => receipt_json(&agent.journal.records()[*index]),
            Self::Prefab(value) => value.clone(),
        }
    }
}

impl Agent<'_> {
    fn commit_world(&mut self, plan: Plan) -> Result<Commit, String> {
        self.claim_plan_ids(&plan)?;
        let record_index = self.journal.len();
        let applied = self
            .world
            .apply_logged(&plan, &mut self.journal)
            .map_err(|diagnostics| format!("应用失败：{diagnostics:?}"))?;
        self.applied
            .insert(self.journal.records()[record_index].tx_id, applied);
        Ok(Commit::World(record_index))
    }

    pub(super) fn apply(&mut self, params: &Json) -> Result<Json, String> {
        let plan_id = required_u64(params, "plan_id")?;
        let base_revision = params
            .get("base_revision")
            .filter(|value| !value.is_null())
            .map(|_| required_u64(params, "base_revision"))
            .transpose()?;
        let key = match params.get("idempotency_key") {
            None | Some(Json::Null) => None,
            Some(Json::String(key)) => Some(key.as_str()),
            Some(_) => return Err("参数 idempotency_key 必须是字符串".to_string()),
        };
        // 回执属于已经提交的计划。重试时当前世界可以已经推进了多个版本。
        if let Some(receipt) = key.and_then(|key| self.apply_receipts.get(key)) {
            if receipt.plan_id != plan_id {
                return Err(format!(
                    "idempotency_key 已用于 plan_id：{}",
                    receipt.plan_id
                ));
            }
            return Ok(receipt.result.receipt(self));
        }

        // 请求中的版本填错时，客户端可以更正参数后重试原计划。
        let current = self.world.revision();
        if let Some(expected) = base_revision.filter(|&revision| revision != current) {
            return Err(format!(
                "应用失败：{EDIT_REVISION_CONFLICT} 请求 base_revision={expected}，当前 revision={current}"
            ));
        }
        let plan = self
            .plans
            .remove(&plan_id)
            .ok_or_else(|| format!("未知 plan_id：{plan_id}"))?;
        let result = match plan {
            PendingPlan::World(plan) => self.commit_world(plan)?,
            PendingPlan::Field(review) => self.commit_world(review.checked(self)?)?,
            PendingPlan::Prefab(plan) => Commit::Prefab(self.apply_prefab(*plan)?),
        };
        let response = result.receipt(self);
        if let Some(key) = key {
            self.apply_receipts
                .insert(key.to_owned(), ApplyReceipt { plan_id, result });
        }
        Ok(response)
    }
}

fn receipt_json(record: &TxRecord) -> Json {
    json!({
        "tx_id": record.tx_id,
        "revision": record.revision,
        "inverse": record.inverse,
    })
}
