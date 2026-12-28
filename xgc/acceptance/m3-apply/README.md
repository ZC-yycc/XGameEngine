# M3 预制体结构性 Apply 验收

## 2026-12-26 变体结构和嵌套实例

格式与写回步骤见[预制体格式与挂载](../../docs/reference.md#预制体格式与挂载)，旧项目升级见[迁移指南](../../docs/migration-guide.md#7-预制体与变体)。交付范围是变体的结构编辑和嵌套资产生命周期。实窗合成和 present 另行验收。

| 路径 | 复验内容 |
|---|---|
| 编辑器项目、独立场景 | 同一资产同时作为基资产和挂载实例，增删成员与组件、重挂父节点、字段与整树还原。引入挂载环后，拒绝写回并保持草稿和场景原文。 |
| JSON-RPC、MCP | 新增叶节点、删除来源、保留组件覆盖、继承内层改动。预览后外部改动依赖时拒绝提交，场景、资产及草稿保持原状。 |
| 项目领号、撤销与重做 | 将另一棵独立实例挂到变体，连续领取外层来源 ID。撤销恢复独立关联。重做和重开保留来源，内层位置继续继承。 |
| Lua | 两层挂载共享同一基资产，展开得到三份去重原文。验证两级来源链，生成后销毁中间根，外层存活且内层分支完整消失。 |
| 体检与打包 | 继承的行不重复占号。挂载分配的 ID 参与项目水位和重复检查。超水位时 cook、pack 都拒绝替换已有发布目录。 |

第一次在旧代码上运行四入口用例时，均报 `unknown field structure`，见[旧实现日志](evidence/composition-red.log)。加入项目水位测试时，错误的来源 ID 仍能 cook 成功，见[发布回归日志](evidence/watermark-red.log)。随后在港口副本上发现，原来已有关联的实体 48 无法作为新挂载写回。修复后两种协议的复验均通过。

### 旧工程迁移和普通资产复验

使用仓库内的 BehaviorsDemo 源码构建插件，按下方三入口步骤重新运行 `verify.py`。XGame 迁出后执行两轮普通预制体编辑，工具栏、MCP、JSON-RPC 的场景、预制体、侧车与清单四组字节摘要一致，三个项目均为 4 场景、38 实体、0 问题。见[三入口 v9 收据](evidence/three-entry-v9.json)。

另取 LanternHarbor 的临时副本，使用一份 v8 普通资产和一份 v8 字段变体验证离线升级。普通体检退出 2，升级预演未创建目录，正式升级保留源目录，只改写这两份预制体，项目锁文件不复制。新目录体检通过，39 个打包文件包含两个世界，整包运行 60 帧得到 `4949c91b38d66dd4`。向旧资产注入场景实例标记后升级退出 2，未创建目标目录。

### 港口项目复验

[复跑脚本](composition.py) 用两份临时的 LanternHarbor 项目，分别通过 `serve`、`mcp` 挂载箱子并保存，再从磁盘重开，从子节点 49 触发整树 Revert。内层 44、45 映射为外层 50、51，项目下一 ID 为 52。变体、场景和清单逐字节一致，原箱子资产未被写回。两次体检均为 2 场景、47 实体、2 个预制体、0 问题，两个包都包含两份资产与侧车。各运行 60 帧后均为 25 实体、2 脚本、哈希 `758eb1f38676eb36`。缺行、内层重复、外层重复三种错误映射均触发体检退出码 2。见[实跑输出](evidence/composition-harbor.log)。

在 `xgc/` 下复跑，脚本只修改临时副本。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:CARGO_INCREMENTAL = '0'
cargo build --locked --offline -p xgc-cli
python -B acceptance/m3-apply/composition.py
cargo test --locked --offline -p xgc-editor --test prefab_variants composition
cargo test --locked --offline -p xgc-agent --test project_authoring composition
cargo test --locked --offline -p xgc-host --test prefab_api nested_instances
cargo test --locked --offline -p xgc-cli --test native_project_check --test upgrade_project
```

## 2026-12-18 普通预制体

2026-12-18 在 XGame 真实迁出项目上验收了普通预制体的组件增删、脚本路径与插件注册键变化。这些操作在已登记的项目场景中可通过工具栏 `Apply` 写回共享资产。来源实体 ID、GUID、项目水位及根资产摆放保持原值。场景草稿由显式 `Save` 落盘。

## 红绿回归

| 用例 | 旧实现 | 修复后 |
|---|---|---|
| 成员新增或删除组件、修改 `Script.paths` | [3 failed](evidence/red-world-structural-apply.log) | 3 passed |
| 成员替换插件注册键 | [1 failed](evidence/red-world-plugin-key.log) | 1 passed |
| 世界层相关回归（含前述 4 项） | | [24 passed](evidence/world-structural-green.log)，2026-12-21 [复跑 24 passed](evidence/current-world.log) |
| 项目编辑器结构 Apply 与撤销边界 | | [1 passed](evidence/task14-editor-structural.log) |

2026-12-21 把资产根原位置 `[2,0,0]` 与实例摆放 `[7,2,-4]` 分开，强化根摆放不回写的断言，并复跑编辑器 prefab、variant、project IDs 与 structural Apply 共 [18 项回归](evidence/current-editor.log)，均通过。

在仓库根执行以下日常回归命令。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked --offline -p xgc-world --test prefab --test project_components
cargo test --manifest-path xgc/Cargo.toml --locked --offline -p xgc-editor --test structural_apply --test prefab --test prefab_variants --test project_ids
```

## 首次对表（协议仅保存场景）

基线为 27 实体的 `scenes/showcase.json`，场景修订 1，项目 ID 水位 42。`Prefabs/Pillar.prefab.json` 中的资产成员为 36、37、38，场景成员 40 对应来源 37。

1. 成员 40 新增 `core.velocity`、项目插件 `behaviors.spinner` 和 `script.lua`，设置脚本路径 `Scripts/Spinner.lua`，编辑器经工具栏 Apply、Save。
2. 脚本路径追加 `Scripts/Jumper.lua`，删除 Velocity 与插件组件，再 Apply、Save。
3. 两个无头入口（MCP 和 JSON-RPC stdio）各自用 `edit.plan`、`edit.apply`、`world.save` 提交相同的场景结构编辑序列。

三份保存场景的 SHA-256 均为 `58bc8f9e813b897e62977d49cf772ca8267616811be356d1f2545a3c8d04916f`，修订 8、27 实体，项目水位仍为 42。编辑器 Apply 后资产的 SHA-256 为 `25ec9072730b6684e0eb812e74060c28493616382afd3da12ddcaf8d0ea4d382`，资产成员 36、37、38 全部保留。三个项目的 `xgc check` 均为 0 问题。完整的 [三入口回执](evidence/three-entry.json) 记录了场景、资产与清单的文件摘要。

2026-12-21 在新的同基线副本上用当前源码的工具栏测试复验，场景、资产与清单的摘要均与前次回执一致，`xgc check` 仍为 0 问题。[工具栏复验日志](evidence/current-toolbar.log)

复验基线可以按[行为插件样例迁移](../../examples/behaviors-plugin/README.md#迁移-xgame-项目)把 `tmp/xgc-migration-inputs/XGame` 迁入一个新目录，再运行已有的工具栏摆放用例，创建并保存第二个 Pillar 实例。它会把成员 39/40/41 加到原有 24 实体的场景中，水位推进到 42。

```powershell
$env:XGC_PREFAB_EDIT_PROJECT = '<新迁出项目绝对路径>'
cargo test --manifest-path xgc/Cargo.toml --locked --offline -p xgc-editor --lib toolbar_prefab_edit_migrated_project -- --ignored --nocapture
```

在该基线的独立副本上，可以重新执行结构性 Apply 工具栏用例。它会编辑、Apply 并保存该副本。

```powershell
$env:XGC_APPLY_PROJECT = '<初始迁出项目副本绝对路径>'
$env:XGC_APPLY_ENTITY = '40'
cargo test --manifest-path xgc/Cargo.toml --locked --offline -p xgc-editor --lib toolbar_structural_apply_migrated_project -- --ignored --nocapture
```

原始验收机的三入口脚本及初始副本在 `tmp/xgc-m3-gaps/acceptance/`，保存本节回执时未把整个迁出项目及临时脚本重复入库。

## 2026-12-21 共享资产三入口复验

`edit.plan_prefab_apply`（MCP 工具 `edit_plan_prefab_apply`）现在和编辑器工具栏共用 `xgc_host::prefab::PrefabApply`。预览冻结草稿修订、来源路径、预制体和涉及场景的原文，提交走 `edit.apply`。重复幂等键只返回已提交回执。场景文件仍由显式保存落盘，删除来源时的关联清理例外。

从仓库根目录运行 [verify.py](verify.py)。它需要 MSVC Cargo、Python 3 与[行为插件映射](../../examples/behaviors-plugin/README.md#迁移-xgame-项目)。输出目录须尚不存在。

```powershell
$env:CARGO_INCREMENTAL = '0'
$env:RUST_TEST_THREADS = '1'
python -X utf8 xgc/acceptance/m3-apply/verify.py $map tmp/xgc-apply-verify
```

脚本从冻结提交提取 `tmp/xgc-migration-inputs/XGame` 并重新迁出，通过工具栏摆放第二个 Pillar，复制三份，再按上节相同的两轮增删组件和修改脚本路径执行。两个协议都实测 25 项。预览时四个文件摘要不变，Apply 仅修改来源资产，Save 仅修改场景。第二次发送相同提交的回执和文件摘要均未变。

| 验收内容 | 工具栏、MCP、JSON-RPC 结果 |
|---|---|
| 共享资产 SHA-256 | `25ec9072730b6684e0eb812e74060c28493616382afd3da12ddcaf8d0ea4d382` |
| 保存场景 SHA-256 | `155840510891e23d35e9f6d602184c9fd98cb2fb26463a0691c4092769421a5a` |
| 场景与清单 | 修订 8，27 实体，水位 42，GUID 元数据与清单字节未变 |
| `xgc check` | 三份均为 4 场景、38 实体、1 预制体、8 脚本、18 资产、0 问题 |

[本轮三入口回执](evidence/asset-apply.json)记录两次协议提交前后的摘要。与初次验收的保存场景逐字段比较，差异仅为实体 21 在新迁出物中已有的 `metallic=1` 和 `metallic_override=true`。旧副本创建于迁移器补齐金属度字段前。两次来源资产摘要一致。

### 回归与边界

旧代码在 4 个新增协议事务用例中报告未知方法，MCP 工具和输入目录的两条断言也失败。初次复验时，变体自身 Apply、独立场景组件 Apply、独立场景协议结构写回分别复现了旧路径的明确拒绝。后续定向回归已覆盖真实场景原文冲突、GUID 改动、草稿过期、保存基准更新、领取来源 ID、重复提交、删除后撤销与回放，同场景另一实例的来源清理，以及项目外独立场景的协议结构 Apply。跨场景变体依赖和提交中断恢复仍由 Store 与编辑器回归覆盖。

```powershell
cargo test --manifest-path xgc/Cargo.toml --offline --locked -p xgc-agent --test mcp --test project_authoring
cargo test --manifest-path xgc/Cargo.toml --offline --locked -p xgc-editor --test prefab --test prefab_variants --test project_ids --test project_components --test structural_apply
cargo test --manifest-path xgc/Cargo.toml --offline --locked -p xgc-store --test prefab_apply --test native_plugins
```

这轮字段写回只修改本层的字段覆盖。将值设回直属基资产的值即可重新继承。修改 `events[0].time` 保留事件名称的继承。预览后任何基资产原文变化都拒绝提交。独立场景支持普通资产的组件增删与脚本路径变更。

### 独立场景结构性 Apply 回归

独立场景现在也支持普通预制体的单叶来源实体增删。删除成员时写回资产并保留当前场景的显式保存边界。新增叶节点时按当前场景和资产的高水位生成来源 ID，Apply 成功后立即把 `PrefabInstance` 关联写回编辑草稿，并标记场景为脏，后续 `Save` 才会落盘。新增实体不是叶节点、一次新增多个叶节点、来源关联缺失等既有拒绝条件保持不变。

旧实现的回归先在 [红灯日志](evidence/red-standalone-structural-20261221.log) 中以“增删预制体成员需要登记场景及项目 ID 水位”失败。修复后的编辑器回归为 [1 passed](evidence/standalone-structural-20261221.log)，覆盖同一独立场景内先删旧成员、再新增叶节点、检查资产成员和来源标记、保存后重读场景的完整序列。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked --offline -p xgc-editor --test prefab standalone_structural_apply_adds_and_removes_source_members -- --nocapture --test-threads=1
```

同一独立场景结构序列也通过了 Agent 的 JSON-RPC `edit.plan_prefab_apply` / `edit.apply` 入口。回归把预制体资产放在项目目录外，覆盖删除来源成员、显式保存、增加一个带父节点的叶实体、预览来源 ID、提交后场景关联、再次保存和撤销。旧实现先在 [协议红灯日志](evidence/red-standalone-protocol-structural-20261221.log) 中拒绝，修复后的 [协议绿灯日志](evidence/standalone-protocol-structural-20261221.log) 为 1 passed。项目目录内的资产仍按登记项目规则要求走已登记场景事务，这不是独立场景协议的夹具。

本轮结构性 Apply 改动完成后执行了 `cargo test --manifest-path xgc/Cargo.toml --locked --offline --workspace --all-targets -j 2 -- --test-threads=1`，235 个 `test result: ok`、0 个失败，完整日志为 [full-test-m3-20261221.log](../../tmp/xgc-goal-1221/full-test-m3-20261221.log)，SHA-256 为 `ce24403d6fd30c4e600f67282a5f763b0ac9f4ee0a6b55dedeb6ee432cfd08e3`。
