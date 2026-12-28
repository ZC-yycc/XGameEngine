# XGC 项目目录

> **体裁为目录指南。** 先确定要编辑的副本。生成与启动步骤见[仓库指南](../README.md#编辑项目源码)，文件格式见[参考手册](../xgc/docs/reference.md#4-磁盘格式版本与只读边界)。

| 仓库相对路径 | 使用者 | 改动会到哪里 |
|---|---|---|
| [projects/Dawnline](Dawnline/README.md) | 关卡作者 | 从空目录建立的独立工程，直接维护原生清单，单独导出到 `dist/Dawnline-Windows` |
| [projects/XGame](XGame) | 开发者、编辑器、构建脚本 | 这里的内容供下次构建使用。共享修改应提交源码和对应登记文件 |
| `dist/XGC/projects/XGame` | `Open-Editor.cmd` | 可编辑副本。保存只影响这份项目，构建会轮换发布目录 |
| `dist/XGC/package` | `Play-XGame.cmd` | 从 `cook.json` 和 `Worlds/scenes/*.xgcb` 读取已经打包的内容。不会跟随编辑器的保存动作更新 |
| `dist/XGame-Windows` | 从发布副本[导出游戏](../xgc/docs/user-guide.md#导出-windows-独立游戏)后交给玩家 | 默认双击 `XGame.exe`。单独更新这份目录，保留开发工具包 |

## XGame 源码里找什么

| 任务 | 所在目录与文件 |
|---|---|
| 查启动场景、构建顺序与插件登记 | [清单模板](XGame/project.xgc.in)和本地生成的 `project.xgc`。共享清单改动要保留模板里的摘要占位符 |
| 改关卡和预制体 | [scenes](XGame/scenes) 存 JSON 世界，[Prefabs](XGame/Prefabs) 存可复用的实体树 |
| 找素材和脚本 | [Resources](XGame/Resources)、[Scripts](XGame/Scripts) 和 [input.ron](XGame/input.ron)。移动资产时保留配套的 `.meta` |
| 改原生行为 | [行为库源码和描述](../xgc/examples/behaviors-plugin)。生成的 `Plugins/` 留在本机 |
| 设置玩家程序 | [Windows 导出配置](XGame/export.windows.json)。授权和私钥通过构建命令提供 |
| 排查新资源未随构建发布 | 对照[文件清单](XGame/files.txt)检查相对路径、依赖和元数据，再看[构建流程](../FLOW.md#构建和发布) |

如果误在发布副本中完成编辑，重建前先[另存为独立工程](../xgc/docs/user-guide.md#识别和另存工程)，再按需对比并合入源码。避免把副本的插件授权、锁文件或生成清单当作源码提交。
