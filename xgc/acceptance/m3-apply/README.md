# M3 预制体结构性 Apply 验收

> **UI02 验收范围**　本分支已撤下旧图形入口。下文的窗口路径、坐标、截图和 `app::` 用例用于核对原操作及待恢复断言，当前不能执行。无头测试须检查实际匹配数。以[编辑器台账](../../../ROADMAP.md#编辑器-ui-框架重构)为准。

## 写回预览与确认

在仓库根目录运行[预制体命令](../../crates/xgc-editor/src/prefab_ops/tests.rs)与[复核操作](../../crates/xgc-editor/src/prefab_ops/tests/review.rs)。Windows 设置 `XGC_SAVE_PROJECT` 为本树准备好的 XGame 副本。去掉 `--include-ignored` 仅运行临时工程。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored prefab_ops::tests::
```

`5c96ad3` 重新预览或取消退出后仍能用旧确认写入来源。现在编辑会话只持有一份计划，刷新开始即废弃旧操作，失败时也不能再确认。隐藏不重读磁盘，恢复后只能用新操作提交原快照。关闭复核、切走场景或请求退出时释放计划。取消退出保留草稿。

另存三份 XGame，各自将 #23 改名。只改名应只写 Pillar。增加子项还要更新 `project.xgc`，移除 #24 还要在 `scenes/showcase.json` 解除关联。确认前、取消后及重复确认时核对写入范围，未写入的文件连修改时间也要保持。原工程只读。

以下交互待 UI20 实窗验证。复核来源、文件、成员编号、旧值和新值以及各档确认按钮的可见性。

| 工作区回归 | 应核对的结果 |
|---|---|
| 改名并移动实例根 | 只出现来源 37 的名称差异。取消或按 Esc 后保持草稿、选择、历史、文件内容和修改时间。无变化时无法确认。 |
| 增加叶节点 | 预览列出新来源、父级和清单。取消不领号，确认只领一次，撤销解除新增绑定。 |
| 删除分支 | 两个场景分别列出将解绑的实体。确认后原实体仍在，撤销不恢复悬空关联。 |
| 共享影响 | 在字段预览和确认之间向另一场景加入实例，旧计划须拒绝提交。检查两层变体、场景名、实例编号、已保存和草稿标记。更改依赖原文后提交失败，原资产不变。 |
| 窗口与选择 | 1280×720、1440×900、1920×1080 依次核对改值、新增、移除。测试底部转右侧、最大化、还原和再次停靠。隐藏再找回应保留计划，关闭再找回须重新预览。 |
| 冲突与关窗 | 外部改写来源或草稿变化后拒绝确认。关窗进入场景保存确认。遇到待恢复事务时，预览不改文件。 |

继续执行[三入口复验](#原生项目三入口复验)，比对两轮组件增删、脚本路径预览与保存后摘要。结果见[实测记录](../../../Docs/决策记录.md#验证与测量)。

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

在仓库根目录运行 [verify.py](verify.py)。工具链需要 MSVC Cargo 和 Python 3。脚本只在新建目录内复制项目、放置第二个 Pillar 和编辑资产，并比较[无头编辑命令](../../crates/xgc-editor/tests/prefab_apply.rs)、MCP、JSON-RPC 三种入口的项目清单、场景、资产、侧车文件摘要。重复提交须幂等。父子变换复验另取三个副本，按顺序平移、旋转、缩放实体 13，核对后代变换和保存后的完整场景。直接拿未放置的工程运行变换测试会因起始修订为 0 失败。必须由本脚本实际放置、撤销、重做和保存得到修订 1，禁止手改修订。可用 `--project` 指定已准备的独立副本。

整树还原从两轮写回后的修订 8 另取三份副本。Editor 锁定写回方 40，选中 23，按根 22 还原。成员 22–24 对应来源 36–38，23 增加顺序为 Spinner、Jumper 的脚本。除三成员修订号和这一个组件，实体与全局变换均保持原值。撤销后回到未修改状态，重做、保存、重开后与修订 9 的预期世界一致。两种协议另验只读预览和重复提交只记一次历史。`report.json` 的 `revert` 段记录三份工程的文件摘要。只有场景可以变化。

在同机 `Cpu` 锁内从仓库根运行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib properties::parity::`，核对[属性与 MCP](../../crates/xgc-editor/src/properties/parity.rs)。嵌套字段还原只改 `events[0].time`，来源变更须拒绝已打开的预览。Windows 另验插件字段编辑、重复输入、无授权拒载、撤销与重做。测试用当前反射注册表和隔离工程，不执行原生库。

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
