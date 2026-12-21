# M3 普通预制体结构性 Apply 验收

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

## 真实迁出项目对表

基线为 27 实体的 `scenes/showcase.json`，场景修订 1，项目 ID 水位 42。`Prefabs/Pillar.prefab.json` 中的资产成员为 36、37、38，场景成员 40 对应来源 37。

1. 成员 40 新增 `core.velocity`、项目插件 `behaviors.spinner` 和 `script.lua`，设置脚本路径 `Scripts/Spinner.lua`，编辑器经工具栏 Apply、Save。
2. 脚本路径追加 `Scripts/Jumper.lua`，删除 Velocity 与插件组件，再 Apply、Save。
3. 两个无头入口（MCP 和 JSON-RPC stdio）各自用 `edit.plan`、`edit.apply`、`world.save` 提交相同的场景结构编辑序列。

三份保存场景的 SHA-256 均为 `58bc8f9e813b897e62977d49cf772ca8267616811be356d1f2545a3c8d04916f`，修订 8、27 实体，项目水位仍为 42。编辑器 Apply 后资产的 SHA-256 为 `25ec9072730b6684e0eb812e74060c28493616382afd3da12ddcaf8d0ea4d382`，资产成员 36、37、38 全部保留。三个项目的 `xgc check` 均为 0 问题。完整的 [三入口回执](evidence/three-entry.json) 记录了场景、资产与清单的文件摘要。

2026-12-21 在新的同基线副本上用当前源码的工具栏测试复验，场景、资产与清单的摘要均与前次回执一致，`xgc check` 仍为 0 问题。[工具栏复验日志](evidence/current-toolbar.log)

复验基线可以按[行为插件样例迁移](../../examples/behaviors-plugin/README.md#迁移-xgame-项目)把 `projects/XGame` 迁入一个新目录，再运行已有的工具栏摆放用例，创建并保存第二个 Pillar 实例。它会把成员 39/40/41 加到原有 24 实体的场景中，水位推进到 42。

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

## 开放边界

MCP 与 JSON-RPC 当前仅支持上述场景结构编辑，缺少向共享预制体资产提交 Apply 的方法。协议入口的资产文件保持原摘要 `2b094a95216982cba11d3e44dd421c8f76665af87ec37b1fd5849c87fd7205f2`。全编辑器动作的无头等价门槛仍待补齐 Apply 提交。变体自身 Apply、结构覆盖、嵌套实例和独立场景结构 Apply 仍开放。
