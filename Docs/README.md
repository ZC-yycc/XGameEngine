# XGC 文档索引

> **体裁为索引与文档规范。** 按问题选择一个维护入口，其他文档只链接。开发规则从[根目录 AGENTS.md](../AGENTS.md)进入。

| 问题 | 维护入口 |
|---|---|
| 怎样构建、运行和交付 | [启动与一键构建](../README.md)、[工程目录](../projects/README.md)、[插件与回放](../xgc/examples/behaviors-plugin/README.md)、[工具及输出](../tools/README.md) |
| 怎样使用编辑器和播放器 | [用户指南](../xgc/docs/user-guide.md)、[发布者签名](../xgc/docs/user-guide.md#95-发布者签名) |
| 哪项已完成、还缺什么 | [ROADMAP](../ROADMAP.md)独占状态和证据链接，[差距分析](差距分析.md)独占优先级 |
| 怎样接续 Editor Goal | [当前编号](../ROADMAP.md#编辑器-ui-框架重构) → [重构任务与验收](../xgc/acceptance/m3-mouse/编辑器框架重构.md) → [原程序与工程](../xgc/acceptance/m3-mouse/ui01.json) · [操作清单](../xgc/acceptance/m3-mouse/ui02.tsv) · [窗口复验](../xgc/acceptance/m3-mouse/README.md) |
| 改哪个模块、守哪些约束 | [源码与回归](../xgc/AGENTS.md#按任务查源码)、[运行流程](../FLOW.md)、[决策记录](决策记录.md)、[迁移约定](架构收敛约定.md) |
| 查询外部契约 | [脚本 API](脚本API.md)、[CLI、MCP、数据格式](../xgc/docs/reference.md)。目标构建可用 `tools/list`、`xgc plan` 和 `xgc schema` 复核 |
| 查性能预算、验收和未通过项 | [验收入口](../xgc/acceptance/README.md)、[微基准](../xgc/bench/README.md)、[交付证据](../ROADMAP.md#验收状态) |

## 维护规则

1. 记录现有行为以当前检出与回归为准。改变契约先改对应手册与测试，脚本同步绑定，落盘字段同步注册、格式版本和往返测试。调度顺序改 FLOW。改变约束须在决策记录补充原因、替代方案、代价与实测，保留原依据。
2. 阶段完成后在 ROADMAP 链接回归或验收，清除过期差距。`[x]` 或 ✅ 只用于已合入且有证据的项，`[ ]` 保持开放。🟨 部分、⬜ 未开始、❌ 缺失、🚫 有决策明确不做。计划本身不计完成。
3. 根目录只放 `README.md`、`ROADMAP.md`、`FLOW.md`、`AGENTS.md` 四份 Markdown。仓库级资料放 `Docs/`，模块和验收随源码。现行文档用稳定名称，禁日期、版本和备份后缀。前 15 行用引用横幅说明体裁、范围和权威入口。
4. 超过 800 行加导航，超过 1500 行按问题拆分。有索引的追加式决策与阶段记录可例外。新建、移动或删除时更新本页和入链，不保留转发壳。
5. 提交前从根目录运行 `powershell -File tools/check-docs.ps1 -Enforce`。另查标题锚点、验收目录、外部引用和脚本依赖，门禁未覆盖全部路径。

## 查阅 Git 历史

撤下完成的计划、旧评审、快照和过期报告前，先保留仍生效的约束、实测、测试输入和复验方法。只读追溯时核对当时的提交、环境与输入。历史结果不能证明本次通过，构建、测试和验收不得从历史恢复输入。

```powershell
git -c core.quotepath=false log --diff-filter=D --name-status -- Docs xgc
git log --follow -- "<文件路径>"
git show "<当时提交>:<仓库相对路径>"
```
