# 构建与检查工具

> **体裁为工具索引。** 下表给出仓库级脚本的职责与输出。命令见[开发指南](../AGENTS.md#常用命令)，引擎运行流程见 [FLOW](../FLOW.md)。

| 工作 | 从哪里查 | 可能写入 |
|---|---|---|
| 双击构建、准备源码项目 | [入口](../一键构建.cmd) → [构建参数和工具链](build-release.ps1) → [项目准备、回放与目录切换](release.ps1) | `xgc/target/`、未签发构建的 `build-release.log`、`dist/` 或[本机项目文件](../projects/README.md) |
| 体检与门禁 | [文档链接](check-docs.ps1)、[架构检查](check-no-compat.ps1)、[原生工作区检查](test-cutover.py) | 常规检查只读，架构基线只能下调 |
| 测试发布、搬迁和恢复 | [发布回归](test-release.ps1)、[产品 CI](../.github/workflows/ci.yml) | `tmp/xgc-release-test-*/` 中的测试副本 |
| 执行 Rust CI 测试 | [测试输出](test-ci.ps1)、[引擎 CI](../.github/workflows/xgc.yml) | Cargo 构建与测试产物 |
| 重新生成示例提示音 | [音频脚本](gen-beep-wav.ps1) | 默认覆盖项目中的 Beep.wav，浏览项目无需运行 |

## 找到正确的输出

- [玩家独立导出](../xgc/docs/user-guide.md#导出-windows-独立游戏)在目标目录生成游戏程序和运行包。工具包里的 `xgc-game.exe` 是导出模板，使用导出目录内带游戏名称的程序启动。

- 发布成功后使用 `dist/XGC/`。查看 `release.json` 了解本次构建的文件摘要、插件和回放结果。签发的包另有 `package.sig`。
- 再次构建可产生 `XGC.previous/` 和 `XGC-<发布标识>/`。失败留下的 `.stage-*/` 只供排查。切换和中断恢复见[发布逻辑](release.ps1)。
- `.xgc-release.lock`、`.xgc-pack.lock`、`.xgc-project.lock` 分别用于发布、打包和项目写入。不能仅凭文件存在判断操作仍在进行。
- `tmp/`、`outputs/` 和 `xgc/tmp/` 可存放本机试验、截图或报告。复查指定任务时只打开对应输出目录。

M1 试验工具位于 [xgc/tools/m1](../xgc/tools/m1)。它们与[验收题面](../xgc/acceptance/m1/README.md)配套使用。
