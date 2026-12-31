# M3 预制体结构性 Apply 验收

## 写回预览与确认

在仓库根目录准备 XGame 后运行。第一条测试命令使用临时场景和真实 Pillar，不启动 GPU。第二条使用独立工程副本和 GPU，图像保存在`XGC_WINDOWS_OUTPUT` 目录中。核对来源、文件、成员编号、旧值和新值，确认按钮应始终可见。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_SAVE_PROJECT = (Resolve-Path 'projects/XGame').Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Force outputs/PrefabReview).FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy_tests::apply::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib preview_xgame_at_three_widths -- --ignored
```

| [工作区回归](../../crates/xgc-editor/src/app/hierarchy_tests/apply.rs) | 应核对的结果 |
|---|---|
| 改名并移动实例根 | 只出现来源 37 的名称差异。取消或按 Esc 后保持草稿、选择、历史、文件内容和修改时间。无变化时无法确认。 |
| 增加叶节点 | 预览列出新来源、父级和清单。取消不领号，确认只领一次，撤销解除新增绑定。 |
| 删除分支 | 两个场景分别列出将解绑的实体。确认后原实体仍在，撤销不恢复悬空关联。 |
| 共享影响 | 在字段预览和确认之间向另一场景加入实例，旧计划须拒绝提交。检查两层变体、场景名、实例编号、已保存和草稿标记。更改依赖原文后提交失败，原资产不变。 |
| 窗口与选择 | 1280×720、1440×900、1920×1080 依次核对改值、新增、移除。测试底部转右侧、最大化、还原和再次停靠。隐藏再找回应保留计划，关闭再找回须重新预览。 |
| 冲突与关窗 | 外部改写来源或草稿变化后拒绝确认。关窗进入场景保存确认。遇到待恢复事务时，预览不改文件。 |

继续执行[三入口复验](#原生项目三入口复验)，比对两轮组件增删、脚本路径预览与保存后摘要。结果见[实测记录](../../../Docs/决策记录.md#验证与测量)。

## 变体动画事件

在仓库根目录沿用上节的三个环境变量，运行[写回窗口](../../crates/xgc-editor/src/app/hierarchy_tests/apply/events.rs)、[继承与撤销](../../crates/xgc-editor/tests/prefab_variants/events.rs)和[两种协议复验](events.py)。输出目录须为新路径。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --test prefab_variants
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored hierarchy_tests::apply:: prefab_event_
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-cli
python -B -X utf8 xgc/acceptance/m3-apply/events.py outputs/VariantEventsCheck
```

- 三档检查 `variant-binding` 和 `variant-order` 的定位键与整表提示。写回时间后仅变体变化，取消重排不改变文件。
- 在基底增加同名事件，核对 `variant-blocked` 指向依赖文件，点击禁用按钮后原件与草稿不变。撤销后另改名称，在 `variant-stale` 检查旧预览失效。刷新得到 `variant-retry`，确认后重新实例化，检查改名与时间覆盖同时生效。
- 港口工程分别通过 JSON-RPC 和 MCP 写回，检查冲突计划、交换基底事件顺序、重开还原和工程体检。两端的场景、基底、变体和清单必须逐字节一致。另在两个独立副本设置一秒动画时长，运行整包 60 步。脚本动态生成变体，核对同一实例依次在第 16、46 步收到 Jump 和 Land。

## 变体动画图

沿用上节的环境变量和编译命令。运行[两层变体](../../crates/xgc-editor/tests/prefab_variants/graph.rs)、[窗口回归](../../crates/xgc-editor/src/app/hierarchy_tests/apply/graph.rs)和[实际播放检查](graph.py)。最后一行使用新的输出目录。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --test prefab_variants -- graph::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored hierarchy_tests::apply::graph:: prefab_graph_ graph_field_
python -B -X utf8 xgc/acceptance/m3-apply/graph.py outputs/VariantGraphCheck
```

- 三档核对 `graph-binding` 中的 Idle 和 3.25，确认只改变体。主动换序时 `graph-order` 标明整张状态表，取消不写。将基底 Walk 改为 Idle 时 `graph-blocked` 禁止写入并指出依赖文件。撤销后改为交换顺序，`graph-stale` 要求刷新。确认 `graph-retry` 后重开检查 Run、Walk 均为 1，Idle 为 3.25。
- 两层变体另验插入新状态、同起止点的两种条件、层与层内状态同时换序、带引号和方括号的参数、遮罩、驱动变化及撤销重做。缺目标、重名和缺参数时比较文件与草稿。
- JSON-RPC 与 MCP 从独立港口工程副本写回并交换顺序。核对文件逐字节相同及只读体检。整包运行 60 步，新实例以 Idle 起播，剪辑时刻 0.8125 和 2.4375 秒的事件应在第 16 和 46 步交给脚本。

## 变体 LOD

在仓库根目录沿用[变体动画事件](#变体动画事件)的环境变量。运行[变体继承检查](../../crates/xgc-editor/tests/prefab_variants/lod.rs)、[写回窗口](../../crates/xgc-editor/src/app/hierarchy_tests/apply/lod.rs)和[独立播放器回放](lod.py)。最后一行使用新目录，需要可用的 GPU。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --test prefab_variants
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored hierarchy_tests::apply:: prefab_event_ prefab_graph_
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-cli -p xgc-player
python -B -X utf8 xgc/acceptance/m3-apply/lod.py outputs/VariantLodCheck
```

- 三档核对 `lod-binding` 中立方体的 3.25 米，`lod-model` 中 24 米换为平面。确认前无写入。取消改模型后试换序，`lod-order` 须标明整表替换。基底重复模型时 `lod-blocked` 禁止写入并指向依赖文件。撤销后交换基底顺序，`lod-stale` 提示刷新，核对 `lod-retry` 后写回。重开检查模型与距离仍配对。
- 两层变体检查近似距离、无限距离、插入新档、两列同改、重名、缺项、旧下标拒绝、撤销重做及恢复继承。冲突时核对文件和草稿。
- 两种协议从独立港口工程副本写回，检查重复模型与重复距离，换序后重开，比较文件原文。在实例上另行换序，分别按球体还原 24 米、按 3.25 米还原立方体。预览后将基底的 24 米改成 18 米，提交须失败，世界快照和历史不变。重新预览须读到 18 米。还原基底后重试，同一幂等键只提交一次，实例编辑不落盘。另取副本只保留相机和动态生成的根，独立播放器回放 8 步。第 2 步相距 2.5 米，第 8 步相距 5 米。分别与关闭 LOD 后固定立方体和固定球体的同帧 PNG 逐字节对照，且须区别于另一个模型。

## 2026-12-26 变体结构和嵌套实例

格式与写回步骤见[预制体格式与挂载](../../docs/reference.md#预制体格式与挂载)。交付范围是变体的结构编辑和嵌套资产生命周期。实窗合成和 present 另行验收。

| 路径 | 复验内容 |
|---|---|
| 编辑器项目、独立场景 | 同一资产同时作为基资产和挂载实例，增删成员与组件、重挂父节点、字段与整树还原。引入挂载环后，拒绝写回并保持草稿和场景原文。 |
| JSON-RPC、MCP | 新增叶节点、删除来源、保留组件覆盖、继承内层改动。预览后外部改动依赖时拒绝提交，场景、资产及草稿保持原状。 |
| 项目领号、撤销与重做 | 将另一棵独立实例挂到变体，连续领取外层来源 ID。撤销恢复独立关联。重做和重开保留来源，内层位置继续继承。 |
| Lua | 两层挂载共享同一基资产，展开得到三份去重原文。验证两级来源链，生成后销毁中间根，外层存活且内层分支完整消失。 |
| 体检与打包 | 继承的行不重复占号。挂载分配的 ID 参与项目水位和重复检查。超水位时 cook、pack 都拒绝替换已有发布目录。 |

第一次在旧代码上运行四入口用例时，均报 `unknown field structure`，见[旧实现日志](evidence/composition-red.log)。加入项目水位测试时，错误的来源 ID 仍能 cook 成功，见[发布回归日志](evidence/watermark-red.log)。随后在港口副本上发现，原来已有关联的实体 48 无法作为新挂载写回。修复后两种协议的复验均通过。

### 原生项目三入口复验

在仓库根目录运行 [verify.py](verify.py)。工具链需要 MSVC Cargo 和 Python 3。脚本只在新建目录内复制项目、放置第二个 Pillar 和编辑资产，并比较工具栏、MCP、JSON-RPC 三种入口的项目清单、场景、资产、侧车文件摘要。重复提交须幂等。父子变换复验另取三个副本，按顺序平移、旋转、缩放实体 13，核对后代变换和保存后的完整场景。

```powershell
$env:RUST_TEST_THREADS = '1'
& '.\一键构建.cmd' -PrepareProject
python -B -X utf8 xgc/acceptance/m3-apply/verify.py tmp/xgc-apply-verify
```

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
cargo test --locked --offline -p xgc-cli --test native_project_check
```
