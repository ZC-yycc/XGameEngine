# XGC 参考手册

本文供接入 XGC 的开发者查阅命令、退出码、MCP/JSON-RPC、文件格式和脚本接口。构建和运行见[用户指南](user-guide.md)，转换旧数据见[迁移指南](migration-guide.md)。历史测量保留各自的版本和日期。

## 1. 契约稳定性分层（先看这一节）

[工作区约定](../AGENTS.md)区分对外契约和内部实现。

| 层级 | 内容 | 说明 |
|---|---|---|
| **保留契约（不要在重构里改名）** | `guid://` 资产身份；实体 ID 跨进程语义；CLI/MCP 的 JSON 字段名与退出码；脚本 API 名字 | 仓库外工具/旧脚本/证据依赖它们。实现可整体替换，名字不能悄悄改。 |
| **可一次性破坏** | 磁盘格式、插件 ABI、内部类型、编辑器状态模型、schema 生成方式 | 版本号上调、旧格式拒读是正常操作；旧数据经 `xgc migrate` 一次性升级。 |
| **会增长但语义稳定** | MCP 工具目录；CLI 子命令表；迁移审计数字 | 工具数会随切片增加（见 §3.1）；CLI 子命令以 §2.2 为准；审计 `registered/missing` 随绑定落地变化。**不要写死数量，按实测/源码记录。** |

项目命令以已生成 `project.xgc` 的工程为输入。仓库源码项目需先运行 `.\一键构建.cmd -PrepareProject`，也可使用一键构建生成的 `dist/XGC/projects/XGame`。构建参数和清单优先级见[用户指南](user-guide.md#21-一键构建与示例工程)。

---

## 2. CLI 子命令、参数与退出码

### 2.1 CLI 实测记录

下表保留 2026-12-17 起的 CLI 回执。XGame 相关路径按 2026-12-28 的原生工程和冻结版迁移输入更新。迁移示例先按[迁移指南](migration-guide.md#提取冻结版本的-xgame-输入)提取旧工程并生成映射。

| 命令 | 退出码 | 实测输出 / 说明 |
|---|---|---|
| `xgc --help`、无参数、未知子命令 | 2 | 顶层 usage 只列部分命令，见 §2.2 和源码（`crates/xgc-cli/src/main.rs`）。help 退出 2 是既定行为。 |
| `xgc schema` | 0 | 2026-12-25 复测为 31 个内建类型，含末尾换行 81,618 字节，去掉换行为 81,617 字节。 |
| `xgc plan` | 0 | 13 个系统按注册顺序分为 9 批，另有 1 个宿主阶段。2026-12-27 在 Windows 两次输出逐字节一致（SHA-256 `40c4b7c173c3fbb0bfc9d4387a086caac3c96578ccba8648b8011d5295eb8664`）。`ui_focus` 之后执行脚本，再由 `animation_state` 读取参数。`engine.describe` 的 `capabilities.sim` 复用同一份系统名。|
| `xgc check projects/XGame`（已准备） | 0 | `check: project=XGame scenes=4 entities=35 prefabs=1 scripts=8 assets=18 problems=0`，随后 `check: OK`。 |
| `xgc migrate tmp/xgc-migration-inputs/XGame <新目录> --dry-run` | 2 | 缺少映射时，`MIGRATE.PLUGIN_MAPPING_MISSING` 点名 `Scenes/components.ron` 中的 Spinner 和 Bobber。不会创建目标目录。 |
| `xgc migrate tmp/xgc-migration-inputs/XGame <新目录> --dry-run --plugin-map <map>` | 0 | `scenes=4 entities=35 copied=39 prefabs=1 prefab_entities=3 components=230 asset_references=26 entity_references=16 unmatched=0`，Lua 名称审计见 §4.5。 |
| `xgc migrate tmp/xgc-migration-inputs/XGame <新目录> --plugin-map <map>` | 0 | 生成 47 个文件。统计与干跑一致，随后 `check` 通过。 |
| `xgc verify-migration`（无参） | 2 | 打印 `用法：xgc verify-migration <旧场景.ron> <世界.json>`。一致时打印 `verify-migration: 一致`（0）；逐实体/字段有差异时退出 1（差异分支见源码 `compare`/`verify.rs` 与 CUTOVER 记录，本轮未造差异样本）。 |
| `xgc script-check`（无参） | 2 | `用法：xgc script-check <脚本.lua>`。通过时 `script-check: <路径> OK`（0）；读文件失败 1；编译诊断 2（`script_cmd.rs`，与运行时同一 Lua 编译器）。 |
| `xgc mcp --project <项目>` | 0（EOF 正常结束） | `initialize` 返回 `serverInfo {name:"xgc", version:"0.1.0"}`，工具发现见 §3。 |
| `xgc mcp --trust-native-plugin …`（无 `--project`） | 2（源码） | 授权只能配项目；两个哈希都是 64 位小写十六进制。 |
| `xgc pack`、`xgc run-cooked` 和 `xgc-player` | 0 | XGame 组件场景的授权回放结果见[迁移指南](migration-guide.md) §8。视觉门禁另见[割接记录](../CUTOVER.md)与[三关回放](../acceptance/m2-course/README.md)。 |

通常 `0` 表示成功，`1` 表示运行、完整性、授权校验或比对失败，`2` 表示用法、参数、项目检查、脚本编译或迁移预检错误。`gate` 遇到 I/O、GPU 或参考目录错误返回 `2`。MCP/JSON-RPC 的进程退出码与工具错误应分开看，详见 §3。

### 2.2 CLI 子命令（`main.rs` 注册）

“来源”列：**实测** = 本轮运行/参数错误验证过；**usage/源码** = 参数取自 `xgc-cli` 的 `用法：` 字符串或分发代码，本轮未逐项重跑。除特殊注明外，退出码遵守上节约定。

| # | 子命令 | 参数（usage / 源码） | 用途 | 来源 |
|---|---|---|---|---|
| 1 | `schema` | 无 | 向标准输出打印组件 schema | 实测 |
| 2 | `check` | `<项目目录 \| project.xgc>` | 只读体检（清单、场景、预制体、父子、ID、GUID/路径、脚本编译） | 实测 |
| 3 | `plan` | 无 | 打印默认调度的系统/批/宿主阶段 | 实测 |
| 4 | `migrate` | `<旧.ron\|旧目录> <新.json\|新目录> [--dry-run] [--plugin-map <映射.json>]` | 旧项目→新项目、原生项目 v1–3→v4 的一次性迁移 | 实测 |
| 5 | `verify-migration` | `<旧场景.ron> <世界.json>` | 旧 RON 重迁结果与目标世界逐实体/字段比对 | 实测（用法）；一致/差异分支见源码 |
| 6 | `mcp` | `[--project <项目目录或 project.xgc>] [--trust-native-plugin <DLL SHA-256>:<描述 SHA-256>]…` | MCP stdio 服务（JSON-RPC） | 实测 |
| 7 | `serve` | 同 `mcp` 的代理选项（`agent_cmd.rs`） | 旧式行分隔 JSON-RPC 会话入口（与 MCP 共用 Agent/适配层） | usage/源码 |
| 8 | `run` | `[帧数]`（默认 60） | 跑内置演示世界（3 个演示实体，不读项目与资产） | usage/源码 |
| 9 | `run-world` | `<世界.json> [帧数] [线程数]` | 无脚本跑世界并输出统计/哈希 | usage；CUTOVER |
| 10 | `run-scripts` | `<世界.json> <资产根> [帧数] [输出.json]` | 带脚本/资产跑世界，可落终态世界 | usage；CUTOVER |
| 11 | `trace` | `<世界.json> [帧数] [资产根] [线程数]` | 逐帧 `frame/entities/revision/hash` 与汇总行 | usage；CUTOVER |
| 12 | `gate` | `<世界.json> <资产根> <参考目录> [总差异%] [结构性%] [--strict-total]` | trace 逐帧对表 + 参考帧差异门禁 | usage/README；CUTOVER |
| 13 | `render-frame` | `<世界.json> <out.ppm> [资产根] [宽] [高] [帧数]` | 渲染单帧到 PPM（与门禁共用渲染路径） | usage；CUTOVER |
| 14 | `cook` | `<项目根> <输出目录> [--delta-from 基包清单]` | 生成资产包或[增量](#增量传输目录) | usage；CUTOVER |
| 15 | `pack` | `<项目根或 project.xgc> <输出目录>` 或 `<世界.json> <项目根> <输出目录>`，均可追加 `--delta-from 基包清单` | 生成含二进制世界、清单和声明的原生插件文件的完整包或增量 | usage；CUTOVER |
| 16 | `run-cooked` | `<输出目录> [帧数] [--scene 场景] [--publisher 公钥 签名文件] [--trust-native-plugin …]…` | 无头运行整包，核对文件、指定的发布者及插件授权 | usage；CUTOVER |
| 17 | `gpu-env` | `[参考目录]` | 探测/对照 GPU 适配器与驱动指纹（供 `gate` 参考） | usage；README |
| 18 | `gpu-probe` | 无参数（见源码） | GPU 能力探测诊断 | 源码 |
| 19 | `mesh-probe` | `<glb 路径>` | 模型解析/包围盒诊断 | usage |
| 20 | `skeleton` | `<模型.glb>` | 骨架/关节清单诊断 | usage |
| 21 | `assets` | `<项目根>` | 只读扫描项目资产目录与元数据 | usage |
| 22 | `clips` | `<剪辑目录\|模型.glb\|模型.gltf>` | 列出/检查动画剪辑 | usage |
| 23 | `input` | `<input.ron>` | 解析并打印输入映射 | usage |
| 24 | `audio` | `<WAV 目录>` | 扫描/列出 WAV 音频 | usage |
| 25 | `mix` | `<输入.wav> <输出.wav>` | 软件混音/写出 WAV | usage |
| 26 | `play` | `<音频.wav>` | **WAV 试听（不是启动游戏）** | usage |
| 27 | `lua` | `<脚本.lua>` | 独立执行 Lua 脚本（无项目宿主） | usage |
| 28 | `script-check` | `<脚本.lua>` | 用运行时同款编译器检查单脚本 | 实测（用法）+源码 |
| 29 | `compare-headless` | `<旧 headless.json> <世界.json>` | 旧端无头统计与 XGC 世界对照 | usage |
| 30 | `image-diff` | `<旧图> <新图> [阈值] [report]` | 两图差异/分桶报告 | usage；回归见 `xgc-cli/tests/image_diff.rs` |
| 31 | `parity` | `<旧图> <新图> [结构性上限%] [内部结构性上限%]` | 轮廓 1px 带 vs 内部的差异拆分门禁 | usage；CUTOVER |
| 32 | `export` | `<路径>` | 导出内置演示世界（3 个 demo 实体）到世界 JSON；**不是项目导出** | 源码 |
| 33 | `import` | `<路径>` | 读取世界 JSON、恢复并打印实体数/revision/hash | 源码 |
| 34 | `render-graph` | 无 | 打印渲染图/资源与 pass 诊断 | 源码 |
| 35 | `bench` | 无（建议 release） | 吞吐/基准测量 | usage；`xgc/AGENTS.md` |
| 36 | `publisher-keygen` | `<新私钥文件>` | 创建发布端密钥，输出 `publisher=<公钥hex>` | [发布者签名](user-guide.md#95-发布者签名) |
| 37 | `sign-package` | `<包目录> <私钥文件> <新签名文件>` | 整包检查通过后签发独立签名，输出公钥 | 同上 |
| 38 | `verify-package` | `<包目录> --publisher <公钥hex> <签名文件>` | 强制验签并复核完整文件表，无需装载插件或运行世界 | 同上 |
| 39 | `apply-delta` | `<基包目录> <增量目录> <输出包目录> [--publisher 公钥hex 签名文件]` | 用基包与增量重建整包，可要求验证目标发布者 | [增量入口](../crates/xgc-cli/src/cook_cmd/delivery.rs) |
| 40 | `recover-package` | `<输出包目录> [--publisher 公钥hex 签名文件]` | 在接收端恢复或核验资产包、可运行包 | [发布事务](../crates/xgc-asset/src/cook/publish.rs) |

`xgc-editor.exe` 与 `xgc-player.exe` 是独立程序（参数见 [user-guide.md](user-guide.md) §5–§6）。`xgc export`/`import` 只服务内置演示世界，旧项目转换请用 `xgc migrate`。

---

## 3. MCP / JSON-RPC 工具面

### 3.1 工具数量与实测口径

2026-12-21 用同一次构建的 `xgc mcp` 和 `xgc serve` 核对了 25 项业务方法，包含 `edit_plan_prefab_apply`。见[三入口验收回执](../acceptance/m3-apply/evidence/asset-apply.json)。2026-12-25 用当时的构建运行 `xgc mcp --project acceptance/real-project/LanternHarbor-xgc` 复测 `tools/list` 仍为 **25 个工具**。集成时按 `tools/list` 发现，变换计划复用 `edit_plan`。
- M3 的变换意图已通过现有 `edit.plan` 接入，工具清单没有新增独立变换方法。任何固定数字都应注明日期并用 `tools/list` 重测。

以下命令任选其一。先按[用户指南](user-guide.md#21-一键构建与示例工程)准备原生源码工程。工具发现无需原生插件执行权限。

```powershell
# PowerShell：把两条消息经 stdin 送入，再取 tools/list 的 name 列表
$req = @(
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}',
  '{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}'
)
$req | .\xgc\target\debug\xgc.exe mcp --project projects\XGame
```

```python
# Python 等价写法（便于统计数量）
import json, subprocess
msgs = [{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}},
        {"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}]
p = subprocess.run([r"xgc\target\debug\xgc.exe", "mcp", "--project", r"projects\XGame"],
                   input="\n".join(map(json.dumps, msgs)) + "\n", capture_output=True, text=True)
for line in p.stdout.splitlines():
    obj = json.loads(line)
    if obj.get("id") == 2:
        print(len(obj["result"]["tools"]), [t["name"] for t in obj["result"]["tools"]])
```

### 3.2 传输与错误语义

- **传输**：`xgc mcp --project …` 在 stdin/stdout 上跑**行分隔 JSON-RPC 2.0**（一行一条消息），不监听端口；EOF 正常退出 0。不启用 `--project` 也可以起会话（此时无注册场景，`world.*` 对世界的操作要先 `world.load`）。
- **方法**：`initialize`、`ping`、`tools/list`、`tools/call`（MCP 适配层，`crates/xgc-agent/src/mcp.rs`）；没有 `id` 的通知不回复。业务方法由 `xgc-agent` 的同名方法实现，工具名 = 方法名把 `.` 换成 `_`，参数与结果**原样透传**，MCP 层不实现第二套世界逻辑。
- **协议版本**：`initialize` 请求 `protocolVersion` 为 `2024-11-05` / `2025-03-26` / `2025-06-18` 之一时原样回显，否则回 `2024-11-05`；`capabilities.tools.listChanged = false`；`serverInfo = {name:"xgc", version:"0.1.0"}`；`instructions` 中给出 `xgc.agent/1`。
- **错误分层**：
  - JSON-RPC 层错误：`{"jsonrpc":"2.0","id":…,"error":{"code":…,"message":…}}`。实测/源码口径：`-32700` 解析失败；`-32601` 未知方法；`-32602` 缺少工具名、未知工具、参数 schema 不合、计划/命令被业务拒绝；Agent 内部/IO 错误为 `-32000`（`xgc-agent/src/lib.rs` 的错误响应）。MCP 回归曾在工具登记前以 `-32602` 失败（CUTOVER 预制体字段还原段）。
  - 工具层错误（`tools/call`）：执行失败返回正常的 JSON-RPC `result`，其中 `isError: true`，`content: [{type:"text", text:"错误信息"}]`；成功为 `isError: false`，`text` 是结果的 JSON 文本（含 `columns` 的查询结果以紧凑 JSON 返回，其余 pretty JSON）。
  - `world.get` 找不到实体等“正常空结果”不是错误（返回 `entity: null` 或对应空值）；只有参数/业务拒绝才是 `-32602`/`isError`。**不要把 `-32602` 当成“引擎崩了”。**

### 3.3 方法 / 工具清单

| JSON-RPC 方法 | MCP 工具名 | 作用（要点） |
|---|---|---|
| `engine.describe` | `engine_describe` | 引擎/协议/组件 schema/命令/方法/世界/能力/限额；Inspector、查询、计划同源 |
| `engine.diagnostics` | `engine_diagnostics` | 诊断码目录（来自 `xgc-base` 常量） |
| `engine.history` | `engine_history` | 事务/撤销历史（`edit.*` 记录） |
| `engine.replay` | `engine_replay` | 回放/读取已记录运行会话（按 `trace_id` 等） |
| `world.query` | `world_query` | 组件查询：过滤、字段选择、分页游标、行/列/紧凑格式 |
| `world.get` | `world_get` | 按实体 ID 取实体；不在当前世界/未加载时返回空 |
| `world.digest` | `world_digest` | 世界状态摘要/哈希（与 `state_hash` 同源语义） |
| `world.stats` | `world_stats` | 实体/组件/系统等统计 |
| `world.validate` | `world_validate` | 体检/校验当前世界数据 |
| `world.load` | `world_load` | 装载世界或项目登记场景（`path`） |
| `world.save` | `world_save` | 保存当前世界（`path`）；需要已装载世界 |
| `world.snapshot` | `world_snapshot` | 取 WorldData 快照（不改变磁盘登记） |
| `world.restore` | `world_restore` | 恢复快照；恢复后会解绑磁盘登记场景，避免来源不明的快照写回项目 |
| `world.explain` | `world_explain` | 解释实体/组件当前值或某字段的状态（参数见 `methods.rs`/`schemas.rs`） |
| `edit.plan` | `edit_plan` | 把命令（SetField/AddComponent/RemoveComponent/Spawn/Despawn/Replace）推演成计划。单实体变换使用 `commands: []` 和 `transform` 对象，与 Gizmo / Inspector 共用计划，自动重算父链与子树全局变换。计划阶段不落盘 |
| `edit.plan_prefab_instantiate` | `edit_plan_prefab_instantiate` | 预制体实例化计划（GUID/项目路径、位置、父节点、`field_overrides`） |
| `edit.plan_prefab_field_revert` | `edit_plan_prefab_field_revert` | 字段级还原计划：`entity` + `component` + `field`（如 `events[0].time`），按来源 ID 读资产值预览 `SetField`，再交 `edit.apply` 提交；值一致时空计划不记撤销；来源不明/只读字段/引用无法对位时拒绝 |
| `edit.plan_prefab_revert` | `edit_plan_prefab_revert` | 传入 `{entity}` 预览整树还原。按来源 ID 认回已有实体，保留世界变换和外部父节点。 |
| `edit.plan_prefab_apply` | `edit_plan_prefab_apply` | 传入 `{entity}` 预览实例写回来源资产。返回 `plan_id`、`base_revision` 和 `preview`，提交与撤销边界见 §3.4。 |
| `edit.apply` | `edit_apply` | 按 `plan_id` 提交，可传 `base_revision` 和 `idempotency_key`。世界编辑改草稿，预制体 Apply 写来源资产。 |
| `edit.revert` | `edit_revert` | 撤销已应用的计划（按计划/事务回滚） |
| `edit.undo` | `edit_undo` | 撤销历史中的上一笔编辑 |
| `script.check` | `script_check` | 脚本检查（与 CLI `script-check` 共用同一个 Lua 编译器；具体返回字段以 `methods.rs` 为准） |
| `sim.run` | `sim_run` | 无头跑仿真：帧数、dt、项目/原生预览、watch、record；返回检查点哈希与观测值 |
| `sim.replay` | `sim_replay` | 按 `trace_id` 重放并核对（`matched` 等） |

> 输入的完整约束见 `crates/xgc-agent/src/schemas.rs` 和当前二进制的 `tools/list`。

### 3.4 关键字段与语义

**`engine.describe`**：顶层键 `engine`、`protocol`（`xgc.agent/1`）、`version`、`components`（注册表 schema，与 `xgc schema` 同源）、`commands`、`methods`、`method_details`、`world`（`revision`、`entities`）、`capabilities`、`limits`。`capabilities` 的具体子键（render/sim/migration/agent/save 等）随切片增长，以实测输出为准；`limits` 至少含查询默认/上限与 `sim.run` 等限制常量。

**`world.query`**：核心参数 `component`（组件名，如 `core.transform`、`behaviors.spinner`）、`offset`、`cursor`、`limit`、`select`（字段投影）、`format`（`rows` / `columns` / `compact`）、`include_defaults`、`filter`（`[{path, op, value}]`，`op` 支持比较类算子）。结果含列定义/行、实体 ID（十进制字符串）、下一页游标（若还有）。`limit` 的缺省/上限由 `schemas.rs` 的 `QUERY_DEFAULT_LIMIT` / `QUERY_MAX_LIMIT` 决定；超出上限/游标非法按 `-32602` 处理。过滤/投影的字段路径与 `world.explain`、`SetField` 共用同一套路径解析（`xgc-reflect::path`）。

**`world.get`**：`{id}`；`id` 输出为十进制字符串（避免 JavaScript `2^53` 精度问题），输入接受十进制字符串或 JSON 整数（`schemas.rs` 的 ID 解析）。未装载世界或找不到实体时返回 `entity: null`，不是错误。实测空会话（未 `--project` 且未 `world.load`）时 `world.get` 按“实体不存在”返回。

`world.load` 同时记录来源路径和文件原文，项目场景还要核对清单登记。`world.save` 显式保存场景草稿。`world.restore` 解除文件绑定，此后写回来源资产前须重新加载文件。

**`edit.plan` 命令面（`Command` 的 JSON 形态）**：外部标签式对象，实体 ID 用十进制字符串、组件用注册名：

```json
{"type":"SetField","entity":"12","component":"core.transform","field":"position","value":{"kind":"vec3","value":[1.0,2.0,3.0]}}
{"type":"AddComponent","entity":"12","component":"behaviors.spinner"}
{"type":"RemoveComponent","entity":"12","component":"core.velocity"}
{"type":"Spawn","data":{...}}
{"type":"Despawn","entity":"12"}
{"type":"Replace","data":{...}}
```

- 计划按顺序推演并校验字段类型/范围、父子关系、重复项；非法命令与空/失效计划被拒绝（`-32602` 或工具 `isError`），**不会落盘**。
- `SetField` 的 `value` 是反射值编码（`{"kind": "...", "value": ...}`；结构体/列表/映射/枚举各有分支，具体见 `xgc-reflect` 与 `xgc schema` 示例）；`core.transform:position` 这类“组件:字段”路径用于查询/解释/字段还原；`events[0].time` 这类带下标路径用于 `edit.plan_prefab_field_revert`。
- 同一会话内，以同一 `plan_id` 和 `idempotency_key` 重试 `edit.apply` 可取回原回执。键与计划不符则拒绝。
#### 将实例写回预制体资产

1. 从已加载场景选择实例成员，调用 `edit.plan_prefab_apply`。只读预览在 `preview[0]` 返回 `source`、成员数 `members`、首个待分配的来源 ID `added_source` 和拟删除的 `removed_sources`。挂载会为所有新成员连续领号，预览不领取 ID。
2. 将返回的 `plan_id`、`base_revision` 连同唯一的 `idempotency_key` 交给 `edit.apply`。提交复核草稿、场景和资产原文。项目写入还在锁内核对清单、GUID、变体继承链和受影响场景。冲突后重新加载并预览。
3. 成功回执包含 `prefab: {source, members}`。纯资产写入的 `tx_id` 为 `null`，`inverse` 为空。新增叶节点或挂载时可通过返回的事务撤销草稿中的来源关联。撤销不会回滚已发布的资产或重新绑定已删除的来源。需要保留场景编辑时另调 `world.save`。

普通资产和变体都可增删组件、重挂成员、添加单个叶节点或删除来源分支。先保存已实例化的场景，再修改结构。删除时只解除指向该资产和该源 ID 的关联，其他场景的实体保留。变体只写本层的结构操作与字段差异。字段恢复到直属基资产与本层结构共同给出的值后，会恢复继承。

要在变体里挂载另一份预制体，先实例化内层资产，再把它的根通过 `core.parent.entity` 挂到外层成员下，选中外层实例执行 Apply。一次挂载一棵完整实例树，其他实体增删分开提交。保存草稿后再改下一次结构。项目会为每个新成员发行外层源 ID，撤销只还原草稿上的绑定，已发行的 ID 不回收。操作时若来源或场景原文发生变化，请重新打开并预览。

独立场景以外层资产绝对路径作为来源。在没有项目清单时，GUID 在该资产所在目录树内解析，新增来源按场景与资产水位分配。独立文件不能绕开项目登记去改动项目资产的 ID 集合。

#### 预制体格式与挂载

普通预制体使用 `form=flat` 和 `world`。变体使用 `form=variant`，先展开 `base`，顺序执行 `structure`，最后投影 `overrides`。基资产和每次挂载都用完整的唯一 GUID。以下示例把一个有两个成员的资产挂到父源 4 下。内层来源 10、20 分别映射到外层 31、32。实际写回由项目领号，示例 ID 只用于说明。

```json
{
  "format_version": 9,
  "kind": "prefab",
  "payload": {
    "form": "variant",
    "base": "guid://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "structure": [
      {"op":"mount","nested":{
        "guid":"guid://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "parent":"4","members":[["10","31"],["20","32"]]
      }}
    ],
    "overrides": []
  }
}
```

| 操作 | 数据与约束 |
|---|---|
| `add` | `entity` 包含新源 ID、修订号和完整组件，父源由 Parent 组件指定 |
| `remove` | `source_id` 指定要删的成员，不能删除资产根 |
| `reparent` | `source_id` 与新父源 `parent`，提交后必须仍为一棵树 |
| `add_component` / `remove_component` | `source_id` 与 `component`，添加时带组件数据，删除时用组件 ID |
| `mount` | `nested` 包含内层 GUID、挂载父源与完整的一一映射。同一资产可挂载多次，各次外层 ID 独立 |

场景组件 `prefab.instance` 只标记外层实例。资产的映射保存每层身份，整树还原按外层源 ID 认回已有场景实体。检查与打包统计各文件发行的 ID，继承行不会重复占号。循环、重复映射、失效的字段覆盖和不完整的映射都会被拒绝。内层成员集合发生变化时，需要同步更新挂载映射，不能靠文件顺序推断。

**`sim.run`** 示例以已加载的 XGame 入口场景为准。原生行为预览需在启动 MCP 时按[用户指南](user-guide.md) §7.2 授权。

```json
{"frames": 60, "dt": 0.016666667, "project": "projects/XGame", "watch": [{"id": 12, "path": "core.transform:position"}], "record": true}
```

- `frames` 必填（正整数，有上限 `MAX_FRAMES`）；`dt` 可选，必须有限且落在 `MIN_DT..=MAX_DT`；`project` 可选，指向原生项目目录/`project.xgc`，**服务端自己装载**项目且要求已登记场景/与启动配置一致（原生行为项目需启动时给 `--trust-native-plugin`）；省略 `project` 时只跑不依赖资产的系统，不能借它预览原生行为。`watch` 最多 `MAX_WATCHES` 项，每项 `id`（实体）+ `path`（如 `core.transform:position`）；`record:true` 记录可回放轨迹。
- 返回核心字段：`frames_run`、`state_hash`（末态）、`checkpoints`（`[{frame, state_hash}]`，含帧号对应的确定性哈希）、`watch`（按项返回 `id`、`path`、`values` 序列）、`trace_id`（`record:true` 时）。`sim.replay {trace_id}` 重放并返回 `matched` 等对比字段（`engine.replay` 为会话级入口）。
- 等待/统计辅助字段：`@watch_checks`（观测值比较次数）与 `@watch_ticks`（运行次数）在 watch 项上回显，用于“值在若干帧内到达”的轮询；它们不是世界状态。
- **已知约束**：`sim.run` 的 `project` 不能与启动时已装载的场景互相覆盖；Agent 的 `record` 轨迹与 `sim.replay` 必须同一输入/同一确定性路径；`sim.run` 不会自动获得授权。错误参数（越界帧数、非法 dt、超限 watch、未登记项目）是 `-32602`/`isError`，不是崩溃。

**`script.check`** 与 **`edit.plan_prefab_*`** 的更多字段：以 `crates/xgc-agent/src/schemas.rs`、`methods.rs` 和对应回归（`crates/xgc-agent/tests/mcp.rs`、`project_authoring.rs`、`mcp_project_components.rs`）为准；本手册只列已核对的行为边界，不抄未验证的键名。

---

## 4. 磁盘格式版本与只读边界

### 4.1 版本表（源码 + 本轮迁移输出核对）

| 数据 | 版本 | 位置 / 备注 |
|---|---|---|
| 原生项目清单 `project.xgc` | **4** | `xgc-store` 项目模块；`next_entity_id`、`scene_catalog` 必填，`native_plugins` 可选。只读写 v4。 |
| 世界 / 事务日志（JSON 包络 + journal） | **7** | `xgc-store/src/lib.rs`；场景 JSON 与 `XGCB` 对应同一世界模型。世界 JSON 顶层 `format_version: 7, kind: "world", payload: {...}`。保存时每个实体占一行，字段值与字符串转义规则不变。读取不依赖换行位置。 |
| 预制体 `*.prefab.json` | **9** | `xgc-store/src/prefab.rs`（含继承和挂载展开）。 |
| 二进制世界 `XGCB` | **9** | [格式入口](../crates/xgc-store/src/binary.rs)与[实体行](../crates/xgc-store/src/binary/rows.rs)。`pack` 输出到 `Worlds/*.xgcb`，固定小端。每 32 行的首行写全量，后续同布局行可沿用上一行的组件和字段顺序。ID 和修订号逐行独立，组件数最高位置位时低 31 位标记变更字段。组件或字段总数超过 31 时写全量。 |
| 烹饪产物 `cook.json` | **4** | [包清单摘要](#包清单摘要)覆盖场景目录、ID 水位、输入、渲染、碰撞和文件表。 |
| 传输清单 `delta.json` | **1** | [增量传输目录](#增量传输目录)只供构建工具使用，运行时仍只读取完整包。 |
| 存档 `Saves/<slot>.sav` | **1** | `xgc-world/src/savegame.rs` 的 `SAVE_FORMAT_VERSION = 1`；RON 文本、原子写、读前校验。 |
| trace（`sim.run`/回放记录） | **1** | `TRACE_FORMAT_VERSION`（`xgc-agent`/`xgc-base` 相关模块；本轮未在产物中复核）。 |
| `entity-id-map.json` | **1** | 迁移输出实测：`{"format_version":1,"files":[{"source":"Scenes/…","target":"scenes/…","ids":{"旧":"新"}}]}`。 |
| 原生行为插件元数据（`Plugins/*.json`） | **1** | 迁移输出实测：`format_version: 1`、`plugin_id`、组件 ID、字段、行为回调/钩子声明；与 DLL 哈希一起进项目清单门禁。 |
| 旧场景 RON | **2** | 离线检查、迁移或单场景对照输入。 |
| 旧项目 RON（`project.ron`） | 旧版本 | 可由 `check` 预检，`migrate` 转换。运行时拒读。 |
| 旧预制体 RON | **6** | 随旧工程迁移。当前项目使用 `Pillar.prefab.json`。 |

运行时只读写当前格式。旧工程只用于离线检查和转换，旧插件需要按 XGC 的接口重新构建。详见[工作区约定](../AGENTS.md)。

#### 包清单摘要

[`cook.json` 第 4 版](../crates/xgc-asset/src/cook/manifest.rs)的 `files[].hash` 是文件完整原文的 BLAKE3 摘要，编码为 64 个小写十六进制字符。`signature` 对 `[version, content, runtime, files]` 的紧凑 JSON 使用同一算法，嵌套对象采用清单类型的序列化字段顺序。文件表按路径严格递增。无密钥摘要用于检测内容变化，发布者身份仍需独立验证。原生插件继续要求 DLL 与描述文件的 SHA-256 成对授权。[旧包重建](user-guide.md#94-打包与发布)。

[发布者签名](../crates/xgc-asset/src/cook/publisher.rs)使用 Ed25519。签名消息依次为 ASCII `xgc-publisher-v1`、一个零字节和上述 `signature` 字段的 64 个小写十六进制 ASCII 字符。签名文件只存 64 字节原始签名。清单排版不影响签名，变更关卡顺序或文件内容后须重新签发。

`verify-package` 必须提供 `--publisher <公钥hex> <签名文件>`。播放器和 `run-cooked` 可用同一选项要求验证身份。公钥由调用方独立指定，长 32 字节，用 64 个十六进制字符表示。校验方先重算清单摘要，再验签，最后使用同一份清单选关并校验全包。指定发布者时缺清单、签名无效或文件校验失败均退出 1，命令用法错误退出 2。[签发与启动示例](user-guide.md#95-发布者签名)。

#### 增量传输目录

[`delta.json`](../crates/xgc-asset/src/cook/delta.rs) 严格包含 `version`（1）、`base`（基包 `cook.json` 的 `signature`）和 `target`（第 4 版完整目标清单）。两端从清单计算内容差集。目标中每个基包没有的文件摘要对应一份 `blobs/<64 位小写十六进制摘要>` 原文。改名和重复内容共享同一摘要，删除由目标文件表缺项表示。空差集只含传输清单。额外文件、链接、缺失或损坏的正文均拒绝。

`apply-delta` 先核对目标清单及指定的发布者，复核本地基包和差集，再逐文件从已验证的字节重建目标。暂存整包须回读通过。原地更新还须在持有发布锁时确认基包清单未换版。用法错误退出 2，增量构建或应用失败退出 1。[双端命令](user-guide.md#96-跨机器增量烹饪)。

### 发布事务恢复

`recover-package` 与全量发布共用父目录锁和恢复逻辑。标记必须是空目录 `.xgc-pack-transaction`，previous 指同级 `.xgc-pack-previous-<输出名>`。下表给出通过校验后的操作。

| 正式目录 | previous | 操作 |
|---|---|---|
| 有标记 | 无 | 清除标记，保留原包 |
| 无 | 有标记 | 将旧包移回正式路径，清除标记 |
| 无标记 | 有标记 | 保留已提交的新包，回收 previous |
| 无标记 | 无 | 复核正式包 |

独立恢复检查两侧的包类型、清单和正文。只有已提交新版旁的旧空占位目录可以没有清单。指定 `--publisher` 时，验证对象始终是最终保留的包。成功退出 0，参数用法错误退出 2。无可用包、归属冲突、校验或文件操作失败退出 1。归属及校验失败时两侧原样保留。文件操作中断可重试。命令不会接管其他发布进程的私有暂存目录。[操作示例](user-guide.md#97-发布中断后离线恢复)。

### 4.2 只读边界

| 入口 | 是否写盘 | 边界与说明 |
|---|---|---|
| `publisher-keygen` / `sign-package` / `verify-package` | 包只读 | 前两者分别在包外独占新建私钥、签名文件，拒绝覆盖。验签命令只读。 |
| `xgc check` | **只读** | 检查清单、场景、预制体、ID、GUID、路径和输入映射，去重编译 Lua。不会改写场景、补 `.meta` 或创建锁文件。发现项目问题时返回 2。 |
| `xgc trace` / `run-world` / `run-scripts` / `run` / `render-frame` / `gate` / `bench` / 播放器 | 项目只读 | 只有显式输出参数（`run-scripts` 的终态 JSON、`render-frame` 的 PPM、回放输出/截图目录、存档槽）会写；播放器仅在脚本请求存档时写 `Saves/<slot>.sav`。 |
| `xgc migrate` | 只写**新目标** | 旧项目/源目录保持逐字节不变；`--dry-run` 不写盘；缺 `--plugin-map` 或体检失败时**不创建目标**；写新目录走暂存/事务，失败清理；重复升级/目标已存在被拒（退出 2，CUTOVER 记录）。 |
| `xgc cook` / `xgc pack` / `xgc apply-delta` / `xgc recover-package` | 输出及其同级暂存和发布锁 | 不加载 DLL。共用 `.xgc-pack.lock`，完整包按事务标记、正式输出和 previous 恢复。增量目录只新建。 |
| `xgc-editor` / Agent `edit.*` | 写项目 | 持 `.xgc-project.lock`，跨文件事务保留原件，支持失败回滚和中断恢复。取消登记的场景拒绝写入。 |
| Agent `world.snapshot` / `world.restore` | 不直接写盘 | 快照只改内存世界；`restore` 解除磁盘场景登记，防止来源不明的快照写回项目。`world.save`/`edit.apply` 才落盘。 |
| 原生插件执行 | **按进程授权** | 编辑、检查及打包只读文件。编辑器 Play、播放器、`run-cooked` 和 Agent 预览需要 `--trust-native-plugin <DLL SHA-256>:<描述 SHA-256>`。启动器固定本次构建的授权，运行时不从待打开的项目或包获取授权。 |

### 4.3 资产 `guid://` 与项目相对路径

- `guid://` 表示资产身份。重命名或移动资产时保留对应 `.meta`，迁移后用 `xgc check` 检查缺失或无法唯一解析的 GUID。`check` 不生成 `.meta`。
- [项目路径规范](../crates/xgc-base/src/path.rs)拒绝越界、不合法的 Windows 设备名和危险路径片段。读文件时按[统一查找顺序](../crates/xgc-asset/src/read_path.rs)解析 GUID 与项目相对路径。`search_paths` 提供有序的读取兜底目录，不改变写入位置。
- 整包读取只在包内登记表查找。新放入目录的同名文件不能抢先命中，也不能替代已登记但缺失的内容。内置几何不会替代缺失资产。
- `xgc migrate` 转换旧项目和场景时会序列化为新格式。需要保留旧 RON 注释时请留存原始输入。

### 4.4 实体 ID 跨进程语义

- 持久实体 ID 使用 `u64`。例如世界 JSON 中用十进制字符串 `"12"` 表示，避免 JavaScript 丢失大整数精度。接口可用的输入类型以各方法 schema 为准。`u64::MAX` 不能用作实体 ID。
- `project.xgc.next_entity_id` 是项目已分配 ID 区间的排他上界，最大值表示耗尽。迁移后的 XGame 使用 1–38，水位为 39。新增实体前由[项目会话](../crates/xgc-store/src/project.rs)预留 ID，编辑后水位可能继续上升。
- [世界数据校验](../crates/xgc-world/src/validate.rs)对同一文件的重复 ID 报 `WORLD.DUP_ENTITY`。[项目检查](../crates/xgc-cli/src/check_cmd/project.rs)对跨文件重复和越过水位分别报 `project.duplicate_id` 与 `project.id_watermark`。预制体继承行不重复占号，`source_id` 是跨文件引用。
- **迁移**：`xgc migrate` 重写实体引用（同文件/跨文件）并输出 `entity-id-map.json`（旧文件 → 新文件、旧 ID → 新 ID）作为审计与验证凭据；原生 `project.xgc` v1–v3 升级到 v4 时尽量保留已有 ID 与水位（v3/v4 保留逻辑名/入口/构建顺序/水位；v1/v2 规则见迁移指南）。`verify-migration` 对单场景逐实体/字段比对迁移结果。
- 运行时通过 `EntityKey` 的索引和代际识别实体换代。跨进程或跨保存版本对照时使用持久 ID。

### 4.5 脚本 API 清单与文档指针

- **契约**：脚本 API **名字**是保留契约；实现可换、名字不改。XGC 的脚本层单轨只认 `.lua`（Rhai 已删除）；生命周期钩子 7 个：`start`、`update`、`fixed_update`、`on_destroy`、`on_collision_enter`、`on_collision_exit`、`on_anim_event`（`crates/xgc-script/src/lifecycle.rs`）。
- **当前审计口径（M4 收口后）**：旧脚本 API 名 `legacy=182`；XGC 已注册同名 `registered=182`；`missing=0`、`standard_only=0`、`extra=0`（`extra=[]`、`xgc=[add,log,remove,set]`，18 分类 `absent` 全空）。M4 把 `warn(ctx,msg)` / `error(ctx,msg)` 的旧签名也注册进来：首参为表/userdata 时写 stderr 且不抛错，否则回退 Lua 标准 `warn`/`error`（`warn("@on")`/`error("msg")` 语义保留）。历史切片 `180/2/2`（M4 前）、`178/4`（存档前）、`169/13`（raycast 前）不是现状。
- [旧 Lua API 名单](../crates/xgc-migrate/src/legacy_lua_api.txt)是迁移审计的对照输入。[审计报告](../crates/xgc-migrate/src/lua_api_report.rs)与[迁移测试](../crates/xgc-cli/tests/migrate_project.rs)记录名称覆盖。单个脚本的编译检查使用 `xgc script-check`。
- 绑定和调度分别见[脚本实现](../crates/xgc-script/src/)与[共用宿主](../crates/xgc-host/src/)。脚本的同帧读写、命令结算和 `time_scale` 差异见[迁移指南](migration-guide.md) §4。

---

## 5. 验收门禁

| 门禁 | 命令 | 现状 / 口径 |
|---|---|---|
| 文档门禁 | `powershell -File tools/check-docs.ps1 -Enforce` | 从仓库根运行。检查范围见[脚本](../../tools/check-docs.ps1)，修改本目录文档后另核对相对链接和命令。 |
| 反兼容门禁 | `powershell -File tools/check-no-compat.ps1 -Enforce` | 基线只许下降，新增命中须核实并处理。 |
| 测试门禁 | `cargo test --manifest-path xgc/Cargo.toml --workspace --locked --offline -j 1` | GPU 测试前设 `$env:RUST_TEST_THREADS = '1'`。自动检查范围见 [CI](../../.github/workflows/xgc.yml)。 |
| 性能门禁 | `xgc-sim/tests/steady_state.rs`（默认不 ignore 的分配预算）、release 吞吐用例（默认 ignore）；`CUTOVER.md` S1–S6 分档记录 | M0 基础计量（字段读、层级、schema）已过；**分档预算仍有未达项**：S1（50k 实体）/ S2（中场景）/ S3（姿态与 GPU）等记录在 CUTOVER 的 S1–S6，S4 批脚本 0.5 ms 子预算已由五轮无表公式批写收口。未能下“全档 60 FPS/预算内”的结论。`xgc bench` 与 release 吞吐用例只作测量，不是 CI 门禁。 |
| 视觉/割接门禁 | `xgc gate`、`xgc parity`、`xgc run-cooked` 完整性校验、m2-course `verify.ps1` | 参考集在 `xgc/acceptance/`（trace + 4 帧 + 三关 golden）；CUTOVER 门槛矩阵 10 行已记通过（证据以 2026-12-03 联合复验为主，后续轮次补充）；跨 GPU/驱动/字体必须同机重生成参考图并写 `env.json`。 |
| 冻结 / 发布 / 回滚 | [一键构建](user-guide.md#21-一键构建与示例工程)、`pack`、`recover-package` | 旧版本冻结在 `xgame-freeze-2026-12-28`。发布中断恢复、[LanternHarbor 隔离演练](../acceptance/m6-real/README.md)和生产回滚分别记录。状态见[割接记录](../CUTOVER.md)。 |

---

## 6. 自查与复现方法（维护文档时用）

```powershell
# 1) 从仓库根执行文档门禁
powershell -File tools/check-docs.ps1 -Enforce

# 2) 反兼容门禁
powershell -File tools/check-no-compat.ps1 -Enforce

# 3) 复测工具面/计数/格式
.\xgc\target\debug\xgc.exe plan
.\xgc\target\debug\xgc.exe schema | Measure-Object -Character   # 或写文件后量字节数
# 原生项目已运行 -PrepareProject。迁移复验使用迁移指南 §1 的 $source 与 $map
.\xgc\target\debug\xgc.exe check projects\XGame
.\xgc\target\debug\xgc.exe migrate $source tmp\xgc-xgame-dry --dry-run --plugin-map $map
# 4) MCP 工具数：见 §3.1 的脚本
```

- **schema 字节口径**：`xgc schema` 的 stdout 末尾有一个换行；`81,618` 是含换行的 `len`，`81,617` 是去掉末尾换行的内容长度。两者类型数都为 31；比较时先统一口径。
- **`plan` 计数口径**以 `systems` 为系统清单，`stages` 中的 `batch` 给出连续系统下标，`host` 单独计数。2026-12-27 移除重复的重力和地面夹持后，旧下标发生变化。接入工具应按名称定位系统，详见[物理固定步](../bench/README.md#五千动态盒物理步)。
- 相对链接从所在文档的目录解析。内部锚点、提取脚本和构建后才生成的路径要分别核对。

---

## 7. 已知限制与差异清单（重要）

- 核对目标构建时用 `plan`、`tools/list` 和 `schema` 查询系统、工具和类型。顶层 usage 只列部分命令，完整入口见 [main.rs](../crates/xgc-cli/src/main.rs)。
- [2026-12-25 校准记录](../acceptance/calibration-20261225/README.md)仅适用于当时版本。图像门禁还需核对 GPU、驱动、字体和同机参考集。准备步骤见[验收说明](../acceptance/README.md)。
- 预制体写回和撤销的边界见 §3.4。自定义着色器、材质与 Rust 行为需按 XGC 的模型复核或重写。
- 构建、样例迁移和固定步回放各有独立的检查范围。涉及生产发布、回滚和性能预算时，请按[割接记录](../CUTOVER.md)核查各项证据。
