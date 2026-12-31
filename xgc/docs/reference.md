# XGC 参考手册

本文面向接入 XGC 的开发者。需要安装工具链或启动项目时请查[用户指南](user-guide.md)。

## 1. 契约稳定性

- 引擎重构保留 `guid://` 资产身份、实体 ID 的跨进程语义、CLI 与 MCP 的 JSON 字段及退出码、脚本 API 名称。
- 磁盘格式和插件 ABI 仅接受当前版本。类型、元数据与编辑器状态使用单一实现。详见[架构收敛约定](../../Docs/架构收敛约定.md)。
- 处理项目时请指定含 `project.xgc` 的目录或该清单本身。源码示例需先[准备插件](user-guide.md#21-一键构建与示例工程)，发布副本位于 `dist/XGC/projects/XGame`。

## 2. CLI 子命令、参数与退出码

### 2.1 退出码

| 返回值 | 说明 |
|---|---|
| 0 | 执行成功。项目体检输出统计与 `check: OK`。stdio 服务正常读到输入结束也返回 0。 |
| 1 | 读取、运行、完整性或授权失败。目录中缺少 `project.xgc`、不能读取入口场景均属于读取失败。图像对比越过阈值也可返回 1。 |
| 2 | 命令用法错误、世界或项目存在问题、Lua 编译异常等。顶层无参数、未知命令、`--help` 均返回 2。`gate` 的 I/O、GPU 和参考集错误也返回 2。 |

具体失败原因以输出的诊断为准。MCP 进程退出码与单次工具错误分开处理，见 §3.2。

### 2.2 CLI 子命令

[命令分发](../crates/xgc-cli/src/main.rs)定义以下入口。带方括号的参数可省略。运行原生插件的授权格式见 §4.2。

| 子命令 | 参数 | 用途 |
|---|---|---|
| `schema` | 无 | 向标准输出打印组件 schema |
| `check` | `[项目目录 \| project.xgc \| 世界.json]` | 缺省校验内建组件目录。项目体检覆盖清单、场景、预制体、ID、GUID、路径与脚本。单世界只按内建组件目录检查 |
| `plan` | 无 | 打印默认调度的系统/批/宿主阶段 |
| `mcp` | `[--project <项目目录或 project.xgc>] [--trust-native-plugin <DLL SHA-256>:<描述 SHA-256>]…` | MCP stdio 服务（JSON-RPC） |
| `serve` | 同 `mcp` 的代理选项（`agent_cmd.rs`） | 行分隔 JSON-RPC 会话，与 MCP 共用 Agent |
| `run` | `[帧数]`（默认 60） | 跑内置演示世界（3 个演示实体，不读项目与资产） |
| `run-world` | `<世界.json> [帧数] [线程数]` | 无脚本跑世界并输出统计/哈希 |
| `run-scripts` | `<世界.json> <资产根> [帧数] [输出.json]` | 带脚本/资产跑世界，可落终态世界 |
| `trace` | `<世界.json> [帧数] [资产根] [线程数]` | 逐帧 `frame/entities/revision/hash` 与汇总行 |
| `gate` | `<世界.json> <资产根> <参考目录> [总差异%] [结构性%] [--strict-total]` | trace 逐帧对表 + 参考帧差异门禁 |
| `render-frame` | `<世界.json> <out.ppm> [资产根] [宽] [高] [帧数]` | 渲染单帧到 PPM（与门禁共用渲染路径） |
| `cook` | `<项目根> <输出目录> [--delta-from 基包清单]` | 生成资产包或[增量](#增量传输目录) |
| `pack` | `<项目根或 project.xgc> <输出目录>` 或 `<世界.json> <项目根> <输出目录>`，均可追加 `--delta-from 基包清单` | 生成含二进制世界、清单和声明的原生插件文件的完整包或增量 |
| `run-cooked` | `<组包目录或游戏.xgpak> [帧数] [--scene 场景] [--publisher 公钥 签名文件] [--trust-native-plugin …]…` | 无头运行整包，核对文件、指定的发布者及插件授权 |
| `gpu-env` | `[参考目录]` | 探测/对照 GPU 适配器与驱动指纹（供 `gate` 参考） |
| `gpu-probe` | 无参数（见源码） | GPU 能力探测诊断 |
| `mesh-probe` | `<glb 路径>` | 模型解析/包围盒诊断 |
| `skeleton` | `<模型.glb>` | 骨架/关节清单诊断 |
| `assets` | `<项目根>` | 只读扫描项目资产目录与元数据 |
| `clips` | `<剪辑目录\|模型.glb\|模型.gltf>` | 列出/检查动画剪辑 |
| `input` | `<input.ron>` | 解析并打印输入映射 |
| `audio` | `<WAV 目录>` | 扫描/列出 WAV 音频 |
| `mix` | `<输入.wav> <输出.wav>` | 软件混音/写出 WAV |
| `play` | `<音频.wav>` | 试听 WAV |
| `lua` | `<脚本.lua>` | 独立执行 Lua 脚本（无项目宿主） |
| `script-check` | `<脚本.lua>` | 用运行时同款编译器检查单脚本 |
| `image-diff` | `<参考图> <待测图> [阈值] [report]` | 两图差异/分桶报告 |
| `parity` | `<参考图> <待测图> [结构性上限%] [内部结构性上限%]` | 轮廓 1px 带 vs 内部的差异拆分门禁 |
| `export` | `<路径>` | 导出内置演示世界到世界 JSON |
| `export-game` | `<工程> [输出目录] [--publisher-key <私钥>] [--trust-native-plugin <DLL摘要:描述摘要>]…` | Windows x64 [独立导出](user-guide.md#导出-windows-独立游戏)，成功输出 `package=` 及运行清单摘要、`export-game:` 和程序路径。参数错误返回 2，导出或复验失败返回 1。 |
| `import` | `<路径>` | 读取世界 JSON、恢复并打印实体数/revision/hash |
| `render-graph` | 无 | 打印渲染图/资源与 pass 诊断 |
| `bench` | 无（建议 release） | 吞吐/基准测量 |
| `publisher-keygen` | `<新私钥文件>` | 创建发布端密钥，输出 `publisher=<公钥hex>` |
| `sign-package` | `<包目录> <私钥文件> <新签名文件>` | 整包检查通过后签发独立签名，输出公钥 |
| `verify-package` | `<包目录> --publisher <公钥hex> <签名文件>` 或 `<游戏.xgpak> --publisher <公钥hex>` | 强制验签并复核完整文件表，无需装载插件或运行世界 |
| `apply-delta` | `<基包目录> <增量目录> <输出包目录> [--publisher 公钥hex 签名文件]` | 用基包与增量重建整包，可要求验证目标发布者 |
| `recover-package` | `<输出包目录> [--publisher 公钥hex 签名文件]` | 在接收端恢复或核验资产包、可运行包 |

`xgc-editor.exe` 与 `xgc-player.exe` 为独立程序，参数见[用户指南](user-guide.md) §5–§6。`gate` 和 `render-frame` 从原生项目清单读取渲染参数。无项目清单时使用默认设置。

## 3. MCP / JSON-RPC 工具面

### 3.1 工具发现

MCP 通过 `tools/list` 发布当前工具与参数。JSON-RPC 服务的 `engine.describe` 给出相同方法目录及世界信息。变换意图通过 `edit.plan` 预览。

`engine.describe` 的 `components.types[].methods` 给出方法名、参数、返回描述、接收者是否可变及开放渠道。选择含 `agent` 的方法，向 `edit.plan` 传下列参数，不能同时使用 `transform` 或非空命令列表。

```json
{"commands":[],"invoke":{"entity":"0","component":"core.transform","method":"translate","args":[{"kind":"vec3","value":[1,0,0]}]}}
```

`result` 是副本求值结果，空返回为 `null`。有变更时按 `plan_id` 调用 `edit.apply`，无变更不分配计划编号。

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
                   input="\n".join(map(json.dumps, msgs)) + "\n", capture_output=True, text=True, encoding="utf-8", check=True)
for line in p.stdout.splitlines():
    obj = json.loads(line)
    if obj.get("id") == 2:
        print(len(obj["result"]["tools"]), [t["name"] for t in obj["result"]["tools"]])
```

### 3.2 传输与错误语义

- `xgc mcp` 和 `xgc serve` 在标准输入输出上传递逐行 JSON-RPC 2.0 消息。两者均不监听网络端口。输入结束后进程正常退出。启动选项 `--project` 绑定清单和原生组件目录。需要操作文件里的实体时，先调用 `world.load`。
- [MCP](../crates/xgc-agent/src/mcp.rs) 接受 `initialize`、`ping`、`tools/list`、`tools/call`，不回复无 ID 通知。请求 `2024-11-05`、`2025-03-26` 或 `2025-06-18` 协议时原样回显，其他值返回 `2024-11-05`。初始化结果中的 `instructions` 包含 `xgc.agent/1`。
- MCP JSON 解析失败返回 `-32700`，未知方法返回 `-32601`，工具名缺失或找不到工具返回 `-32602`。找到工具后的业务拒绝由 `result.isError=true` 和 `content[0].text` 报告。成功时 `isError=false`，同一字段存放 JSON 文本。
- 直接调用 `serve` 的方法时，错误通过 `error.code=-32000` 与 `error.message` 报告。方法与 MCP 工具共用[同一目录](../crates/xgc-agent/src/methods.rs)。

### 3.3 方法 / 工具清单

| JSON-RPC 方法 | MCP 工具名 | 作用（要点） |
|---|---|---|
| `engine.describe` | `engine_describe` | 引擎/协议/组件 schema/命令/方法/世界/能力/限额；Inspector、查询、计划同源 |
| `engine.diagnostics` | `engine_diagnostics` | 诊断码目录（来自 `xgc-base` 常量） |
| `engine.history` | `engine_history` | 事务/撤销历史（`edit.*` 记录） |
| `engine.replay` | `engine_replay` | 从会话基准快照重放事务并替换世界，清空可回滚事务 |
| `world.query` | `world_query` | 组件查询：过滤、字段选择、分页游标、行/列/紧凑格式 |
| `world.get` | `world_get` | 按实体 ID 取实体；不在当前世界/未加载时返回空 |
| `world.digest` | `world_digest` | 世界状态摘要/哈希（与 `state_hash` 同源语义） |
| `world.stats` | `world_stats` | 实体/组件/系统等统计 |
| `world.validate` | `world_validate` | 体检/校验当前世界数据 |
| `world.load` | `world_load` | 装载世界或项目登记场景（`path`），打开时[按父链刷新派生变换](../../Docs/决策记录.md#组件与模拟) |
| `world.save` | `world_save` | 保存当前世界（`path`）；需要已装载世界 |
| `world.snapshot` | `world_snapshot` | 取 WorldData 快照（不改变磁盘登记） |
| `world.restore` | `world_restore` | 恢复快照；恢复后会解绑磁盘登记场景，避免来源不明的快照写回项目 |
| `world.explain` | `world_explain` | 解释模型抽取与排除原因，传 `physics_with` 时还检查指定刚体的形状重叠 |
| `edit.plan` | `edit_plan` | 把命令（SetField、AddComponent、RemoveComponent、Spawn、Despawn、Replace）推演成计划。单实体变换使用 `commands: []` 和 `transform` 对象，与 Gizmo / Inspector 共用计划，自动重算父链与子树全局变换。计划阶段不落盘 |
| `edit.plan_prefab_instantiate` | `edit_plan_prefab_instantiate` | 预制体实例化计划（GUID/项目路径、位置、父节点、`field_overrides`） |
| `edit.plan_prefab_field_revert` | `edit_plan_prefab_field_revert` | 传入 `entity`、`component` 和 `field`（如 `events[0].time`），按来源 ID 读取资产值。还原局部变换时，`preview` 同时列出派生变换，各条 `SetField` 均有 `before` 和 `after`，由 `edit.apply` 一次提交。值一致时空计划不记撤销。LOD 的 `levels[i].max_distance` 按模型定位，`levels[i].model` 按距离定位，`i` 只指定实例行。来源不明、只读或引用无法对位时拒绝。确认前重新解析来源，成员、路径、目标值或版本变化后须重新预览。网格和 LOD 模型会检查文件、GUID 和外链。预览后模型被替换时，修正来源再申请新计划 |
| `edit.plan_prefab_revert` | `edit_plan_prefab_revert` | 传入 `{entity}` 预览整树还原。按来源 ID 认回已有实体，保留世界变换和外部父节点。 |
| `edit.plan_prefab_apply` | `edit_plan_prefab_apply` | 传入 `{entity}` 预览实例写回来源资产。返回 `plan_id`、`base_revision` 和 `preview`，提交与撤销边界见 §3.4。 |
| `edit.apply` | `edit_apply` | 按 `plan_id` 提交，可传 `base_revision` 和 `idempotency_key`。世界编辑改草稿，预制体 Apply 写来源资产。 |
| `edit.revert` | `edit_revert` | 撤销已应用的计划（按 `tx_id` 回滚） |
| `edit.undo` | `edit_undo` | 撤销历史中的上一笔编辑 |
| `script.check` | `script_check` | 脚本检查（与 CLI `script-check` 共用同一个 Lua 编译器；具体返回字段以 `methods.rs` 为准） |
| `sim.run` | `sim_run` | 无头跑仿真：帧数、dt、项目/原生预览、watch、record；返回检查点哈希与观测值 |
| `sim.replay` | `sim_replay` | 按 `trace_id` 重放并核对（`matched` 等） |

> 输入的完整约束见 `crates/xgc-agent/src/schemas.rs` 和当前二进制的 `tools/list`。

### 3.4 关键字段与语义

**`engine.describe`** 返回 `engine`、`protocol`（`xgc.agent/1`）、`version`、`components`、`commands`、`methods`、`method_details`、`world`、`capabilities`、`limits`。`components` 是当前注册表的 schema，项目原生组件也会列出。`world` 提供修订号和实体数，`capabilities.sim` 使用默认系统名称，`capabilities.migration` 返回空数组，`limits` 提供查询默认条数和上限。

**`world.query`** 可按 `component` 注册名和 `filter` 对象筛选。`select` 指定投影字段，`columns` / `compact` 格式都要求提供 `select`。省略投影时返回 `entities`。下面的请求读取世界中局部 Y 坐标小于零的实体位置。

```json
{"component":"core.transform","select":["core.transform:position"],"filter":{"path":"core.transform:position","axis":"y","op":"lt","value":0.0}}
```

- `limit` 超限时按 `engine.describe.limits.query_max` 截断。`cursor` 优先于 `offset`，传入上一页的 `next_cursor` 并保持筛选条件。会话或世界版本变化后重新查询。
- `include_defaults=false` 时，列描述里的 `default_rows` 记录使用默认值的半开区间。其余空值仍表示缺失。`compact` 格式按页编码，按列描述中的 `prefix` 或 `dictionary` 恢复非空值。
- `world.get` 接受十进制字符串或整数 ID。找不到实体时返回 `entity: null`。
- `world.load` 记录来源路径与文件原文，项目场景还要核对清单登记。`world.save` 按加载原文校验后写回，目标丢失或被修改会拒绝。导出到其他路径仅允许新文件，原绑定保持。`world.restore` 解除文件绑定，此后写回来源资产前须重新加载文件。

**`edit.plan`** 接受 `commands` 数组，每条命令用单个命令名作为对象的键。实体 ID 使用十进制字符串，组件 ID 使用整数。以下为 XGame 入口场景中实体 12 的局部位置修改预览，`257` 是该场景 `core.transform` 的组件 ID。可通过 `world.get` 查询实际 ID。

```json
{"commands":[{"SetField":{"entity":"12","component":257,"field":"position","value":{"kind":"vec3","value":[1.0,2.0,3.0]}}}]}
```

- `SetField` 的 `field` 相对于组件，`value` 使用反射值编码。`AddComponent` 的 `component` 是含组件号和字段表的 `ComponentData`。`Spawn` 和 `Replace` 使用 `data` 传入 `EntityData`。完整类型见 `edit_plan.inputSchema`。
- 普通世界计划的 `preview` 按命令顺序报告各次字段赋值的 `before`、`after`。联动开关变化时 `linked` 是字段名、旧值和新值组成的数组。核对 `valid` 和 `diagnostics` 后再提交。
- `writes` 描述应用普通世界计划的影响。场景需另存，`scene` 为假，`save_target` 是当前绑定的文件或空值。`undoable` 表示能撤销世界修改。登记场景中生成实体时 `project` 和 `ids_reserved` 为真，提交会推进项目 ID 水位，撤销不退号。
- 使用变换意图时传 `commands: []` 和 `transform` 对象。预览不会落盘，提交前检查诊断和版本。
- 同一会话内用相同 `plan_id` 和 `idempotency_key` 重试 `edit.apply` 可取回原回执。键与计划不符会拒绝。

#### 将实例写回预制体资产

1. 从已加载场景选择实例成员，调用 `edit.plan_prefab_apply`。在 `preview[0]` 检查下表。预览不领取 ID，不恢复未完成的磁盘事务。取消时丢弃计划即可。
2. 将返回的 `plan_id`、`base_revision` 连同唯一的 `idempotency_key` 交给 `edit.apply`。提交复核草稿、场景和资产原文。项目写入还在锁内核对清单、GUID、变体继承链和受影响场景。冲突后重新加载并预览。
3. 成功回执包含 `prefab: {source, members}`。纯资产写入的 `tx_id` 为 `null`，`inverse` 为空。新增叶节点或挂载时可通过返回的事务撤销草稿中的来源关联。撤销不会回滚已发布的资产或重新绑定已删除的来源。需要保留场景编辑时另调 `world.save`。

| 预览字段 | 读取方式 |
|---|---|
| `entity`、`source`、`asset`、`variant`、`members` | 所选场景实体、实例来源、目标文件、是否变体和写回后的成员数。工程内的文件路径相对工程根，独立来源使用绝对路径。 |
| `changes[]` | 按来源编号 `source_id` 排列。`add_member` / `remove_member` 带名称与父来源编号。`add_component` / `remove_component` 带组件名和字段对列表。`set_field` 带组件名、相对路径 `path` 和反射值 `before`、`after`。根摆放和派生坐标不计入差异。 |
| `added_source`、`last_added_source`、`removed_sources` | 新编号的闭区间及拟移除的来源编号列表。无新增时两个端点均为 `null`。编号使用十进制字符串。 |
| `writes_manifest`、`scene_writes[]` | 是否更新清单水位，以及需要解除关联的场景 `scene` 和该场景中的实体编号 `entities`。只复核原文的场景不列入。提交时已发行的编号即使后续写入冲突也不会回收。 |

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

变体中 Animator 的 `events` 覆盖使用[定位键](../crates/xgc-world/src/prefab_ops/tables.rs)。`events["name:Land"].time` 按名称改时间，`events["time:0.125"].name` 按精确单精度时刻改名称，`events["pair:0.125:Land"]` 匹配原行并替换两列。`single` 仅用于基底恰有一行的情况。键使用 JSON 字符串转义。增删或移动完整记录时用 `events` 覆盖整表。变体文件对动画事件的数字下标覆盖一律拒绝，已有这类文件须核对基底后重新写明定位键。场景实例编辑仍使用当前行的数字下标。依赖冲突时 `edit.plan_prefab_apply` 返回 `valid=false` 和 `EDIT.APPLY_FAILED` 诊断，保留差异预览。

变体的[动画图定位键](../crates/xgc-world/src/prefab_ops/graph/bindings.rs)仅用于资产覆盖。例子有 `machine.states["Idle"].speed` 和 `layers["machine:Upper"].machine.Enabled.states["Aim"].looping`。层名前缀区分 `clip:` 与 `machine:`，只有权重可跨驱动类型。转场键是 [TransitionKey](../crates/xgc-world/src/state_machine_components.rs) 的 JSON 字符串，含 `from`、`to`、`test`，再按字段路径的字符串规则转义。变体不能按数字下标寻址这些列表。已有下标覆盖需对照原基底重写。直接覆盖列表表示固定该表。实例的 `SetField` 和按来源还原仍使用当前实例路径。

变体中 `render.lod` 的 `levels["model:builtin://cube"].max_distance` 按原模型匹配，`levels["distance:8"].model` 按原距离匹配。两列一起修改用 `levels["pair:8:builtin://cube"]` 匹配原行。距离使用有限单精度数的最短往返表示，正负零都写 `0`。模型标识按原文匹配，键按 JSON 字符串转义。增删或整行移动时用 `levels` 替换列表。变体资产拒绝使用数字下标，旧覆盖须对照原基底重写。实例的 `SetField` 仍用字段下标。

**`sim.run`** 示例以已加载的 XGame 入口场景为准。原生行为预览需在启动 MCP 时按[用户指南](user-guide.md) §7.2 授权。

```json
{"frames": 60, "dt": 0.016666667, "project": "projects/XGame", "watch": [{"id": 12, "path": "core.transform:position"}], "record": true}
```

- `frames` 必填（0 至 `MAX_FRAMES` 的整数）；`dt` 可选，必须有限且落在 `MIN_DT..=MAX_DT`；`project` 可选，指向原生项目目录/`project.xgc`，**服务端自己装载**项目且要求已登记场景/与启动配置一致（原生行为项目需启动时给 `--trust-native-plugin`）；省略 `project` 时只跑不依赖资产的系统，不能借它预览原生行为。`watch` 最多 `MAX_WATCHES` 项，每项 `id`（实体）+ `path`（如 `core.transform:position`）；`record:true` 记录可回放轨迹。
- 返回核心字段：`frames_run`、`state_hash`（末态）、`checkpoints`（`[{frame, state_hash}]`，含帧号对应的确定性哈希）、`watch`（按项返回 `id`、`path`、`values` 序列）、`trace_id`（`record:true` 时）。`sim.replay {trace_id}` 重放并返回 `matched` 等对比字段。
- **已知约束**：`sim.run` 的 `project` 不能与启动时已装载的场景互相覆盖；Agent 的 `record` 轨迹与 `sim.replay` 必须同一输入/同一确定性路径；`sim.run` 不会自动获得授权。越界帧数、非法 dt、超限 watch 或未登记项目会按 §3.2 返回错误。

**`script.check`** 与 **`edit.plan_prefab_*`** 的更多字段：以 `crates/xgc-agent/src/schemas.rs`、`methods.rs` 和对应回归（`crates/xgc-agent/tests/mcp.rs`、`project_authoring.rs`、`mcp_project_components.rs`）为准；本手册只列已核对的行为边界，不抄未验证的键名。

---

## 4. 磁盘格式版本与只读边界

### 4.1 版本表

| 数据 | 版本 | 位置 / 备注 |
|---|---|---|
| 原生项目清单 `project.xgc` | **5** | 必填 `game_id`（32 位小写十六进制）、`next_entity_id`、`scene_catalog`，可选 `native_plugins`。见[升级方法](user-guide.md#升级工程与重建游戏包)。 |
| 世界 / 事务日志（JSON 包络 + journal） | **7** | `xgc-store/src/lib.rs`；场景 JSON 与 `XGCB` 对应同一世界模型。世界 JSON 顶层 `format_version: 7, kind: "world", payload: {...}`。保存时每个实体占一行，字段值与字符串转义规则不变。读取不依赖换行位置。 |
| 预制体 `*.prefab.json` | **9** | `xgc-store/src/prefab.rs`（含继承和挂载展开）。 |
| 二进制世界 `XGCB` | **9** | [格式入口](../crates/xgc-store/src/binary.rs)与[实体行](../crates/xgc-store/src/binary/rows.rs)。`pack` 输出到 `Worlds/*.xgcb`，固定小端。每 32 行的首行写全量，后续同布局行可沿用上一行的组件和字段顺序。ID 和修订号逐行独立，组件数最高位置位时低 31 位标记变更字段。组件或字段总数超过 31 时写全量。 |
| 烹饪产物 `cook.json` | **5** | [包清单摘要](#包清单摘要)覆盖场景目录、ID 水位、输入、渲染、碰撞和文件表。`runtime.game_id` 必填，来自工程，独立世界显式为 `null`。 |
| 传输清单 `delta.json` | **1** | [增量传输目录](#增量传输目录)只供构建工具使用，运行时仍只读取完整包。 |
| 存档 `Saves/<slot>.sav` | **1** | `xgc-world/src/savegame.rs` 的 `SAVE_FORMAT_VERSION = 1`；RON 文本、原子写、读前校验。 |
| [玩家设置](user-guide.md#玩家设置) `settings.json` | **1** | [Preferences](../crates/xgc-host/src/preferences.rs) 保存 JSON。字段为 `version`、`language`、`volume`（0–100）、`quality`（`null`、`Low`、`Medium`、`High`）、`bindings`（按动作或轴方向记录的单键覆盖）。 |
| [游戏译文](user-guide.md#六语界面) `locales.ron` | 无独立版本 | 可选的工程根文件。RON 映射从词条 ID 指向一份或多份按语言代码区分的译文，随包记录摘要。`check` 分别用 `text.catalog`、`text.binding`、`text.reference`、`text.glyph` 标识表结构、输入绑定、静态引用与本机缺字。 |
| [Windows 导出配置](user-guide.md#配置与命令行) `export.windows.json` | 无独立版本 | 严格 JSON，拒绝未知字段。配置和项目许可文件可随工程另存。 |
| [玩家资源包](../crates/xgc-asset/src/cook/game/archive.rs) .xgpak | **1** | 144 字节头部由 8 字节版本标记、8 字节小端索引长度、两个 64 字节的 BLAKE3 十六进制摘要（索引、配套程序）组成。其后是至多 64 MiB 的 UTF-8 JSON 索引，含应用名、版本、许可、可选签名与运行清单。文件原文按清单顺序连续排列。 |
| 原生行为插件元数据（`Plugins/*.json`） | **1** | `format_version`、`plugin_id`、组件 ID、字段、行为回调与钩子声明。版本和授权规则见[原生行为插件](../examples/behaviors-plugin/README.md)。 |

`sim.run` 的回放记录保存在当前会话中。一次新的成功记录会替换前一份记录，避免使用过期的 `trace_id`。

#### 包清单摘要

[`cook.json` 第 5 版](../crates/xgc-asset/src/cook/manifest.rs)的 `files[].hash` 是文件完整原文的 BLAKE3 摘要，编码为 64 个小写十六进制字符。`signature` 对 `[version, content, runtime, files]` 的紧凑 JSON 使用同一算法，嵌套对象采用清单类型的序列化字段顺序。文件表按路径严格递增。无密钥摘要用于检测内容变化，发布者身份仍需独立验证。原生插件继续要求 DLL 与描述文件的 SHA-256 成对授权。[打包与发布](user-guide.md#94-打包与发布)。

[发布者签名](../crates/xgc-asset/src/cook/publisher.rs)使用 Ed25519。签名消息依次为 ASCII `xgc-publisher-v1`、一个零字节和上述 `signature` 字段的 64 个小写十六进制 ASCII 字符。签名文件只存 64 字节原始签名。清单排版不影响签名，变更关卡顺序或文件内容后须重新签发。

`verify-package` 必须提供独立取得的公钥。正式资源包内含签名，开发包目录另传签名文件。播放器和 `run-cooked` 可用 `--publisher <公钥hex> <签名文件>` 要求验证独立签名。公钥由调用方独立指定，长 32 字节，用 64 个十六进制字符表示。校验方先重算清单摘要，再验签，最后使用同一份清单选关并校验全包。指定发布者时缺清单、签名无效或文件校验失败均退出 1，命令用法错误退出 2。[签发与启动示例](user-guide.md#95-发布者签名)。

#### 增量传输目录

[`delta.json`](../crates/xgc-asset/src/cook/delta.rs) 严格包含 `version`（1）、`base`（基包 `cook.json` 的 `signature`）和 `target`（第 5 版完整目标清单）。两端从清单计算内容差集。目标中每个基包没有的文件摘要对应一份 `blobs/<64 位小写十六进制摘要>` 原文。改名和重复内容共享同一摘要，删除由目标文件表缺项表示。空差集只含传输清单。额外文件、链接、缺失或损坏的正文均拒绝。

`apply-delta` 先核对目标清单及指定的发布者，复核本地基包和差集，再逐文件从已验证的字节重建目标。暂存整包须回读通过。原地更新还须在持有发布锁时确认基包清单未换版。用法错误退出 2，增量构建或应用失败退出 1。[双端命令](user-guide.md#96-跨机器增量烹饪)。

### 发布事务恢复

`recover-package` 与全量发布共用父目录锁和恢复逻辑。标记必须是空目录 `.xgc-pack-transaction`，previous 指同级 `.xgc-pack-previous-<输出名>`。下表给出通过校验后的操作。

| 正式目录 | previous | 操作 |
|---|---|---|
| 有标记 | 无 | 清除标记，保留原包 |
| 无 | 有标记 | 将上一版包移回正式路径，清除标记 |
| 无标记 | 有标记 | 保留已提交的新包，回收 previous |
| 无标记 | 无 | 复核正式包 |

独立恢复检查两侧的包类型、清单和正文。只有已提交新版旁的空占位目录可以没有清单。指定 `--publisher` 时，验证对象始终是最终保留的包。成功退出 0，参数用法错误退出 2。无可用包、归属冲突、校验或文件操作失败退出 1。归属及校验失败时两侧原样保留。文件操作中断可重试。命令不会接管其他发布进程的私有暂存目录。[操作示例](user-guide.md#97-发布中断后离线恢复)。

### 4.2 只读边界

| 入口 | 是否写盘 | 边界与说明 |
|---|---|---|
| `publisher-keygen` / `sign-package` / `verify-package` | 包只读 | 前两者分别在包外独占新建私钥、签名文件，拒绝覆盖。验签命令只读。 |
| `xgc check` | **只读** | 检查清单、场景、预制体、ID、GUID、路径和输入映射，去重编译 Lua。不会改写场景、补 `.meta` 或创建锁文件。发现项目问题时返回 2。 |
| `xgc trace` / `run-world` / `run-scripts` / `run` / `render-frame` / `gate` / `bench` / 播放器 | 项目只读 | 可写入显式指定的终态、图像及回放目录。存档和玩家设置只写入[各宿主的用户目录](user-guide.md#用户数据与存档)。 |
| `xgc cook` / `xgc pack` / `xgc apply-delta` / `xgc recover-package` | 输出及其同级暂存和发布锁 | 不加载 DLL。共用 `.xgc-pack.lock`，完整包按事务标记、正式输出和 previous 恢复。增量目录只新建。 |
| `xgc export-game` | 输出目录、同级暂存、发布锁与旧版 | 运行成品 `--verify`，两步自动化使用临时用户目录。只有核验通过才切换输出。 |
| `xgc-editor` / Agent `edit.*` | 写项目 | 持 `.xgc-project.lock`，跨文件事务保留原件，支持失败回滚和中断恢复。取消登记的场景拒绝写入。 |
| Agent `world.snapshot` / `world.restore` | 不直接写盘 | 快照只改内存世界；`restore` 解除磁盘场景登记，防止来源不明的快照写回项目。`world.save`/`edit.apply` 才落盘。 |
| 原生插件执行 | **按进程授权** | 编辑、检查及打包只读文件。编辑器 Play、播放器、`run-cooked` 和 Agent 预览需要 `--trust-native-plugin <DLL SHA-256>:<描述 SHA-256>`。启动器固定本次构建的授权，运行时不从待打开的项目或包获取授权。 |

### 4.3 资产 `guid://` 与项目相对路径

- `guid://` 表示资产身份。重命名或移动资产时保留对应 `.meta`，移动后用 `xgc check` 检查缺失或无法唯一解析的 GUID。`check` 不生成 `.meta`。
- [项目路径规范](../crates/xgc-base/src/path.rs)拒绝越界、不合法的 Windows 设备名和危险路径片段。读文件时按[统一查找顺序](../crates/xgc-asset/src/read_path.rs)解析 GUID 与项目相对路径。`search_paths` 提供有序的读取兜底目录，不改变写入位置。
- 整包读取只在包内登记表查找。新放入目录的同名文件不能抢先命中，也不能替代已登记但缺失的内容。内置几何不会替代缺失资产。

### 4.4 实体 ID 跨进程语义

- 持久实体 ID 使用 `u64`。例如世界 JSON 中用十进制字符串 `"12"` 表示，避免 JavaScript 丢失大整数精度。接口可用的输入类型以各方法 schema 为准。`u64::MAX` 不能用作实体 ID。
- `project.xgc.next_entity_id` 是项目已分配 ID 区间的排他上界，最大值表示耗尽。示例 XGame 使用 1–38，水位为 39。新增实体前由[项目会话](../crates/xgc-store/src/project.rs)预留 ID，编辑后水位可能继续上升。
- [世界数据校验](../crates/xgc-world/src/validate.rs)对同一文件的重复 ID 报 `WORLD.DUP_ENTITY`。[项目检查](../crates/xgc-cli/src/check_cmd/project.rs)对跨文件重复和越过水位分别报 `project.duplicate_id` 与 `project.id_watermark`。预制体继承行不重复占号，`source_id` 是跨文件引用。
- 运行时通过 `EntityKey` 的索引和代际识别实体换代。跨进程或跨保存版本对照时使用持久 ID。

### 4.5 脚本 API

- [Lua 绑定](../crates/xgc-script/src/)只接受 `.lua` 脚本。挂载脚本只识别七个生命周期钩子，包括 `start`、`update`、`fixed_update`、`on_destroy`、`on_collision_enter`、`on_collision_exit` 和 `on_anim_event`。
- `warn(ctx, msg)` 与 `error(ctx, msg)` 在首参为表或 userdata 时写日志。以字符串调用时沿用 Lua 的标准行为。
- `xgc script-check <脚本.lua>` 使用与运行时相同的编译器，单独的编译检查不执行脚本。调度与项目预览由[共用宿主](../crates/xgc-host/src/)驱动。

## 5. 验收门禁

| 范围 | 入口 |
|---|---|
| 代码与架构 | [工作区开发约定](../AGENTS.md)，[CI](../../.github/workflows/xgc.yml) |
| 构建与搬迁 | [一键构建](user-guide.md#21-一键构建与示例工程)、[发布脚本测试](../../tools/test-release.ps1) |
| 图像与游戏回放 | `xgc gate`、`xgc parity`、[三关验收](../acceptance/m2-course/README.md) |
| 发布中断与签名回滚 | `recover-package`、[LanternHarbor 演练](../acceptance/m6-real/README.md) |
| 分档性能 | [验收说明](../acceptance/README.md)、[微基准](../bench/README.md) |

## 6. 维护参考手册

从仓库根目录执行下列检查。调试版工具和 XGame 源码工程需按[用户指南](user-guide.md) §2 准备。

```powershell
powershell -File tools/check-docs.ps1 -Enforce
powershell -File tools/check-no-compat.ps1 -Enforce
python -B -X utf8 tools/test-cutover.py
.\xgc\target\debug\xgc.exe plan
.\xgc\target\debug\xgc.exe schema
.\xgc\target\debug\xgc.exe check projects\XGame
```

- `plan.systems` 是系统清单。`stages` 内的 `batch` 给出连续系统下标，宿主阶段 `host` 单独计数。接入工具应按名称定位系统。
- `schema` 的标准输出包含末尾换行。复核字节数时应使用相同的编码和换行约定。
- 调用 §3.1 的工具发现命令核对接口。对照 §2.2 与命令分发，验证文档相对链接和内部锚点。
