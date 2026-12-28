# M3 预制体结构性 Apply 验收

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
