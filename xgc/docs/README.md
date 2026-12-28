# XGC 文档索引

[XGameEngine](../../README.md) 使用 [XGC 工作区](../Cargo.toml)。首次运行请从[一键构建与示例工程](user-guide.md#21-一键构建与示例工程)开始。日常开发使用仓库里的 XGC 原生项目，无需运行迁移工具。

## 按任务查找

| 任务 | 文档 |
|---|---|
| 构建、打开 XGame、运行游戏包，或准备可编辑的源码工程 | [用户指南](user-guide.md) §2–§6 |
| 调试 CLI、接入 MCP、核对退出码和磁盘格式 | [参考手册](reference.md) §2–§4 |
| 从旧 RON 工程或早期 XGC 版本迁入，核对 GUID 和实体 ID | [迁移指南](migration-guide.md) §1–§7 |
| 构建 Spinner 和 Bobber 原生组件，验证项目和包回放 | [行为插件](../examples/behaviors-plugin/README.md) |
| 对包签名、离线校验或修复中断的发布 | [用户指南](user-guide.md#95-发布者签名) §9.5–§9.7 |
| 核对冻结版本与回滚演练 | [迁移指南](migration-guide.md) §8、[割接记录](../CUTOVER.md) |

## 复验与维护

- [割接记录](../CUTOVER.md)汇总各项证据与未通过项。构建产物、样例回放和生产发布验收各自记录。
- [验收参考集](../acceptance/README.md)和[三关回放](../acceptance/m2-course/README.md)说明怎样生成、比对同机证据。[2026-12-25 校准记录](../acceptance/calibration-20261225/README.md)只反映对应版本。
- [XGC 开发约定](../AGENTS.md)与 [CI 工作流](../../.github/workflows/xgc.yml)列出工作区检查。工具、调度和类型数量请用目标构建的 `tools/list`、`xgc plan` 和 `xgc schema` 核对。
- 旧引擎冻结在 `xgame-freeze-2026-12-28`（`1734c51`）。只有离线迁移演练需要按[准备步骤](migration-guide.md#1-迁移前准备检查清单)从冻结版本提取旧输入。
