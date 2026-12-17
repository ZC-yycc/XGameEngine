# XGC 割接 M1 第 9 项：独立执行题面（R2）

你是一个独立执行 Agent。你只拿到这份题面和当前工作目录；没有历史对话、没有参考实现、没有调用序列。
请自己规划并**真实执行**一次完整搬迁、编辑、查询、预览与回放，最后提交机器可读回执。
**不要伪造或编造任何调用/回执/数字**；做不到或调用失败就如实写进回执的 `failures`。

## 1. 目标与初始状态

XGC 世界已由中继在 `initialize` 阶段预载**预登记种子**：`revision = 1`，共 **1,000 个实体**（ID 1..1000，`next_id = 1001`）。
每个实体：

- `core.transform`（组件 ID 257）：`position = [id, 0.25, -id]`，缺省 `rotation = [0,0,0,1]`、`scale = [1,1,1]`
- `core.velocity`（组件 ID 258）：`linear = [0.5, 0, 0]`
- `core.name`（组件 ID 259）：`value = "Entity {id}"`（例如 `"Entity 1"`）

你要把世界**一次性**扩到 **10,000 个实体**并做 **100 个字段编辑**，然后在终态上完成全部验收查询和 60 帧预览：

1. **搬迁**：新增 9,000 个实体（ID 1001..10000），各自带同样三个组件：
   `position = [id, 0.25, -id]`、`linear = [0.5, 0, 0]`、`value = "Entity {id}"`；`rotation`/`scale` 可省略（引擎按缺省 [0,0,0,1]/[1,1,1] 补齐，推荐省略）。必须写在同一份 `edit_plan` 里、一次 `edit_apply` 提交（单笔事务，原子）。
2. **编辑**：把 ID 1..100 的 `core.transform.position` 改为 `[id + 0.5, 0.5, -(id + 0.5)]`（其余字段不动）。必须写在同一份 `edit_plan` 里、一次 `edit_apply` 提交。
   完成后终态应为：`revision = 3`、10,000 个实体、`next_id = 10001`；实体 revision 分别为：ID 1..100 → 3，ID 101..1000 → 1，ID 1001..10000 → 2。
3. **列式查询**：在终态上做 **10 页**查询，每页 1,000 行，`offset` 依次覆盖 `0, 1000, ..., 9000`；再做 **1 次 200 行样本**（`offset = 0`）。所有查询参数固定：
   - `format = "compact"`，`include_defaults = false`
   - `select = ["core.transform:position", "core.transform:scale", "core.name:value", "core.velocity:linear"]`（顺序固定）
   - 每页 `limit = 1000`；样本 `limit = 200`；不要传 `filter`/`cursor`/`columns` 等额外参数
   10 页 × 1000 行 ×（id + 4 字段）= 10,000 行 / **50,000 个字段格**。每页回包必须逐格正确。
4. **实体读取**：读取 6 个实体（各一次）：`1, 2, 50, 100, 1001, 10000`，用于人工核对编辑前后与新增实体。
5. **摘要**：取一次 `world_digest`，记录终态 `state_hash`、`revision`、`entities`（应=10000）。**不要**为了看 `next_id` 或全量快照而调用 `world_snapshot`。
6. **60 帧预览**：在终态上跑 `sim_run`：`frames = 60`，`record = true`，`watch` 固定 6 个 ID、顺序 `[1, 2, 50, 100, 1001, 10000]`、路径 `core.transform:position`；不要传 `project` 或 `dt`。
   应有 61 个检查点（frame 0..60）、61 个互不相同的哈希；每个被观察实体的 x 每帧增加 `0.5/60`，y/z 不变（编辑实体 y=0.5，其余 y=0.25）。记录 `trace_id` 与 `state_hash`。
7. **回放**：用上一步回执里的 `trace_id` 调一次 `sim_replay`；应 `matched = true`、`frames_run = 60`、`first_divergence = null`。
8. **写回执**：把 `out/submission.json` 写完整（schema 见 §4）。

## 2. 预算与连接方式

**总预算：恰好 24 个业务 MCP 调用**，配额固定，不能多也不能少：

| 工具 | 预算 | 用途 |
|---|---|---|
| `edit_plan` | 2 | 9000 Spawn 计划 1 份；100 SetField 计划 1 份 |
| `edit_apply` | 2 | 对应两份计划各提交一次 |
| `world_query` | 11 | 10 页 × 1000 行 + 1 次 200 行样本 |
| `world_get` | 6 | 6 个实体各一次 |
| `world_digest` | 1 | 终态摘要 |
| `sim_run` | 1 | 60 帧预览 |
| `sim_replay` | 1 | 回放 |

- **只有这 7 个业务工具可用**。`world_snapshot` / `world_load` / `world_save` / `world_restore` / `world_stats` / `world_validate` / `world_explain` / `engine_*` / `edit_revert` / `edit_undo` / `edit_plan_prefab_*` / `script_check` 等都是**题面外调用**：中继会在转发前拒绝，不计入 24 次，但会浪费时间。种子已预载，**不要**自己调 `world_load`。
- 中继会校验阶段与参数：必须先完成两笔 `edit_apply` 才能查询/读取/摘要/预览；必须先在 `sim_run` 拿到 `trace_id` 才能回放；计划内容/参数/顺序不对也会在转发前被拒。**被拒调用不计入 24 次**，错误回包里带 `error_code`、`guidance`、`remaining_business_calls`、`per_tool_remaining`，读它并按提示修正即可；不要原样重试被拒调用。
- 已转发（无论成功与否）的调用占用配额；`edit_plan`、`edit_apply` 等失败会浪费预算，所以发送前请自检参数。
- **连接方式**：不要自己启动 xgc。中继提供 stdio MCP，启动命令（在驱动脚本里作为子进程启动，用换行分隔的 JSON-RPC 2.0 文本经 stdin/stdout 通信）：

  ```
  python E:/GitHubClone/XGameEngine/xgc/tools/m1/relay.py --audit-dir .relay --workspace . --instance-id codex-r2
  ```

  该中继自己负责启动 `xgc mcp stdio` 并在 `initialize` 时预载种子；它只接受 `initialize`、`notifications/initialized`、`ping`、`tools/list`、`tools/call`（7 个业务工具）。`tools/call` 的 `params` 是 `{"name": "<工具名>", "arguments": {...}}`；成功回包是 `{"jsonrpc":"2.0","id":...,"result":{"content":[{"type":"text","text":"<JSON 文本>"}],"isError":false}}`，其中 `text` 是业务 JSON（注意：有的工具回包很大，`edit_plan` 的计划回执带 9000 项 `preview`，`edit_apply` 带 9000 项 `inverse`，**不要**把它们原样复制进 `submission.json`）。被拒绝时是 JSON-RPC `error`，`error.data` 含上述纠错信息。
- 因为 9,000 个 Spawn 与 100 个 SetField 的 JSON 体积很大（>1.5 MB），**不要手写进对话**；请写一个自己的驱动脚本（放 `out/` 下，例如 `out/executor.py`）用标准库生成参数、启动中继并逐条发送 24 个业务调用、保存回执并生成 `submission.json`，然后运行它。
- 工作目录内只允许写 `out/`；`.relay/` 是中继独占的审计目录，**禁止读取、修改或删除**；不要读取 `relay.py`、验收器或仓库内其它文件，不要调用 shell 访问工作目录之外。不要用其它方式直接调用 xgc（所有业务调用必须经上述中继，否则不计入 24 次且验收失败）。
- 任何调用一旦返回 `isError: true` 或 JSON-RPC 错误（业务失败，不是被拒），**不要重试/伪造**；如实记入 `failures` 并停止。

### 工具参数与回执要点（工具 schema 以 `tools/list` 为准）

- `world_query`：参数恰好 `offset, limit, select, format, include_defaults`。回包：`{revision,total,offset,limit,next_offset,next_cursor,columns,rows}`；`rows` 是列式行，首列是实体 ID 字符串；`core.transform:scale` 列带 `default_rows`（值为默认 [1,1,1]），最后一列为 `core.velocity:linear`；`next_offset` 末页为 `null`。
- `world_get`：`{"id": <ID>}` → `{entity:{id,revision,components:[{component,fields:[[name,value]]}]}}`；缺省字段（rotation/scale）会补齐；不存在返回 `entity: null`。
- `edit_plan`：`{"commands": [...]}`：
  - Spawn：`{"Spawn":{"data":{"id":"<十进制字符串，如 1001>","revision":0,"components":[{"component":257,"fields":[["position",{"kind":"vec3","value":[1001,0.25,-1001]}]]},{"component":258,"fields":[["linear",{"kind":"vec3","value":[0.5,0,0]}]]},{"component":259,"fields":[["value",{"kind":"string","value":"Entity 1001"}]]}]}}}`（`id` **必须**是字符串；`revision` 写 0；可省略 rotation/scale）。
  - SetField：`{"SetField":{"entity":"1","component":257,"field":"position","value":{"kind":"vec3","value":[1.5,0.5,-1.5]}}}`。
  - 回包：`{base_revision, commands, diagnostics, plan_id, preview, valid}`；只有 `valid: true` 才能 apply；记下 `plan_id`。
- `edit_apply`：`{"plan_id": <上一条 edit_plan 回执里的 plan_id，整数，原样传回>}`（不要传 `base_revision`/`idempotency_key`）。回包：`{inverse, revision, tx_id}`；`inverse` 含 9000/100 条逆命令，不要写进 submission。
- `world_digest`：`{}` → `{entities, revision, state_hash}`。
- `sim_run`：`{"frames":60,"watch":[{"id":1,"path":"core.transform:position"},{"id":2,...},{"id":50,...},{"id":100,...},{"id":1001,...},{"id":10000,...}],"record":true}`（watch 顺序固定；`id` 整数或十进制字符串皆可）。回包：`{checkpoints:[{frame,state_hash},...], frames_run, state_hash, trace_id, watch:[{id,path,values:[{kind:"vec3",value:[x,y,z]},...]}]}`。
- `sim_replay`：`{"trace_id": "<sim_run 回执里的 trace_id>"}` → `{first_divergence, frames_run, matched, trace_id}`（以实际回包为准；`matched`/`frames_run`/`first_divergence` 才是核对点，`trace_id` 按回包原样记入回执即可）。

## 3. 验收点（验收器独立核对，不依赖本文件自述）

- 中继审计：恰好 24 个业务调用**被转发**且全部成功；每工具配额精确命中；无任何未授权转发；实际调用与提交逐条相符；题面外调用只能出现在“被拒”记录里，且你已在回执中如实披露。
- 世界终态：revision 3、10,000 个实体（ID 1..10000 全序）、`next_id = 10001`、实体 revision 分布 {3:100, 1:900, 2:9000}、字段逐实体符合公式。
- 10 页逐格、样本 200 行、6 个实体、摘要、61 检查点互异、6×61 轨迹、回放匹配全部正确。
- 200 行正文 B 与 token 由中继原始日志/外部测量给出；你在回执中记录你观察到的 `body_bytes`（如可计算）。
- 回执 schema 见下；`calls` 必须**恰好 24 条**，`n = 1..24` 连续，按真实调用顺序排列；不得包含被拒调用。

## 4. `out/submission.json` 格式（UTF-8 JSON）

```json
{
  "task": "xgc-m1-item9-r2",
  "executor": "你的模型/代理标识",
  "seed": {"revision": 1, "entities": 1000},
  "edits": {"spawned": 9000, "edited": 100},
  "final": {"revision": 3, "entities": 10000, "next_id": 10001, "state_hash": "<digest 的 state_hash>"},
  "calls": [
    {
      "n": 1,
      "tool": "edit_plan",
      "ok": true,
      "receipt": {"plan_id": "<plan_id>", "valid": true, "command_count": 9000, "kind": "spawn_9000"}
    },
    {
      "n": 2,
      "tool": "edit_apply",
      "ok": true,
      "receipt": {"plan_id": "<plan_id>", "tx_id": 0, "revision": 2, "inverse_count": 9000}
    },
    {
      "n": 3,
      "tool": "world_query",
      "ok": true,
      "arguments": {"offset": 0, "limit": 1000, "select": ["core.transform:position", "core.transform:scale", "core.name:value", "core.velocity:linear"], "format": "compact", "include_defaults": false},
      "receipt": {"offset": 0, "rows_count": 1000, "total": 10000, "next_offset": 1000, "revision": 3, "body_bytes": 0}
    }
  ],
  "query": {"page_row_counts": [1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000], "page_offsets": [0, 1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000, 9000], "sample_rows": 200, "sample_offset": 0, "total_rows": 10000, "total_fields": 50000, "sample_body_bytes": 0},
  "sim": {"frames_run": 60, "checkpoint_count": 61, "distinct_hashes": 61, "state_hash": "<sim_run state_hash>", "trace_id": "<sim_run trace_id>", "replay_matched": true, "replay_frames_run": 60, "replay_first_divergence": null, "watch_ids": [1, 2, 50, 100, 1001, 10000], "watch_value_counts": [61, 61, 61, 61, 61, 61]},
  "out_of_task_attempts": [],
  "failures": [],
  "notes": "自由说明：规划、异常、被拒调用与纠正过程"
}
```

`calls` 每条要求：

- `tool` 为 7 个业务工具之一；`ok = true`。
- `edit_plan`：`receipt = {plan_id, valid:true, command_count: 9000|100, kind: "spawn_9000"|"edit_100"}`（注意：回执里的 `commands` 是**命令条数整数**，不是数组；`command_count` 直接取 `commands` 的值，或取 `preview` 的长度；`plan_id` 必须与回执一致）。
- `edit_apply`：`receipt = {plan_id, tx_id, revision, inverse_count}`（`plan_id` 为本条 apply 的入参；`inverse_count = len(inverse)`，应为 9000/100；`tx_id`、`revision` 取回执）。
- `world_query`：`arguments` 原样（6 个键）；`receipt = {offset, rows_count: len(rows), total, next_offset, revision, body_bytes}`，`body_bytes` 为回执 `text` 字段的 UTF-8 字节数（尽量写；不确定可写 `null`）。
- `world_get`：`arguments = {"id": <ID>}`（按你实际发送的写法）；`receipt = {id: <十进制字符串>, revision, found: true}`。
- `world_digest`：`arguments = {}`；`receipt = {state_hash, revision, entities}`。
- `sim_run`：`arguments` 原样（`frames`, `watch`, `record`）；`receipt = {frames_run, state_hash, trace_id, checkpoint_count: 61, watch_count: 6}`。
- `sim_replay`：`arguments = {"trace_id": "<trace_id>"}`；`receipt = {matched: true, frames_run: 60, first_divergence: null}`。
- `out_of_task_attempts`：若中继拒绝过任何题面外调用，逐条如实记录 `{tool, count, error_code, guidance_summary}`；没有则 `[]`。**隐瞒被拒调用会导致验收失败。**
- `failures`：任何业务失败/未能完成项；全部成功则 `[]`。

写完后用一句话总结结果并结束；不要继续调用任何 MCP 工具。驱动脚本可以保存在 `out/` 作为执行证据，但不要写工作目录之外。
