# XGC 使用与开发手册

> **体裁为索引。** 使用操作看用户指南，字段和协议看参考手册。阶段状态由[仓库路线图](../../ROADMAP.md)维护，其他主题见[仓库文档目录](../../Docs/README.md)。

查实现时从[工作区任务表](../AGENTS.md#按任务查源码)进入 [modules](modules)，按主题选一页。文件路径从 `xgc/` 起算，页面内链接直接打开源码。

| 任务 | 文档 |
|---|---|
| 构建、打开 XGame、运行游戏包或准备源码工程 | [用户指南](user-guide.md#21-一键构建与示例工程) |
| 调用 CLI、连接 MCP、确认退出码和文件格式 | [参考手册](reference.md) |
| 开发 Spinner 和 Bobber、核对插件与项目回放 | [原生行为插件](../examples/behaviors-plugin/README.md) |
| 发布者签名、跨机更新和中断恢复 | [用户指南](user-guide.md#95-发布者签名) §9.5–§9.7 |
| 验证游戏回放和签名包回滚 | [三关回放](../acceptance/m2-course/README.md)、[交付演练](../acceptance/m6-real/README.md) |
| 核查可复现证据、性能与开放问题 | [验收说明](../acceptance/README.md)、[差距与优先级](../../Docs/差距分析.md) |

工作区检查见 [XGC 开发约定](../AGENTS.md)与 [CI 工作流](../../.github/workflows/xgc.yml)。接入自动化工具时用目标构建的 `tools/list`、`xgc plan` 和 `xgc schema` 查询命令、调度和类型。
