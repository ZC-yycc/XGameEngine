# XGame Core（XGC）

> **Editor 迁移分支**　用 `xgc-editor [PATH]` 打开编辑窗口，或按[入口说明](xgc/docs/user-guide.md#工作窗口)只读检查和截图。面板功能、试玩和整包启动仍在复验。请勿把本分支作为发行版本使用。进度见[编辑器台账](ROADMAP.md#编辑器-ui-框架重构)。

> **体裁为使用指南。** 这个仓库的产品入口是 XGC。引擎工作区位于 [xgc](xgc/Cargo.toml)，示例项目位于 [projects/XGame](projects/XGame)。已验证范围和开放问题见[验收状态](ROADMAP.md#验收状态)。

## 选对工作目录

| 目标 | 从这里开始 |
|---|---|
| 只读检查工程 | 准备工程后按[编辑项目源码](#编辑项目源码)运行无头检查 |
| 玩一关并查看完整工程 | [破晓航线](projects/Dawnline/README.md)提供跳台关、跨进程续玩、通关场景和 Windows 导出步骤 |
| 制作自己的关卡 | [用收集关制作第一关](xgc/docs/user-guide.md#用收集关制作第一关)、[创建空白工程](xgc/docs/user-guide.md#从空文件夹创建工程)或[另存已有工程](xgc/docs/user-guide.md#识别和另存工程) |
| 导出玩家能双击的游戏 | 保存后点击 **Export Game**，参见[配置和分发步骤](xgc/docs/user-guide.md#导出-windows-独立游戏) |
| 换材质、查找哪些对象在用它 | [给 Ground 换材质并检查引用](xgc/docs/user-guide.md#给-ground-换材质并检查引用) |
| 看模型、切换网格、定位引用 | [给 Bouncer 换模型](xgc/docs/user-guide.md#给-bouncer-换模型) |
| 为实体挂载脚本、调整执行顺序 | [挂载和定位 Lua 脚本](xgc/docs/user-guide.md#挂载和定位-lua-脚本) |
| 试听、替换音效，查找场景和脚本引用 | [试听和替换音频](xgc/docs/user-guide.md#试听和替换音频) |
| 同时观察场景和游戏相机，单步检查 HUD | [Scene 与 Game](xgc/docs/user-guide.md#scene-与-game) |
| 从 Play 报错找到实体和脚本行，修复后验证 | [查看 Play 诊断](xgc/docs/user-guide.md#查看-play-诊断) |
| 维护随引擎交付的示例 | 修改 [projects/XGame](projects/XGame)，先核对[项目与发布副本的区别](projects/README.md) |
| 改引擎、插件或自动化 | 看[仓库约定](AGENTS.md)，按[模块索引](xgc/AGENTS.md#按任务查源码)定位实现与测试 |
| 排查构建、回放或发布 | 看[工具与输出目录](tools/README.md)，再对照[运行流程](FLOW.md) |
| 了解规划与取舍 | [差距分析与建议](Docs/差距分析.md)和[决策记录](Docs/决策记录.md) |

## 在 Windows 上构建和运行

安装 Rust MSVC、Visual Studio C++ 构建工具和 Windows SDK，首次构建需能获取 Cargo 锁定的依赖。CI 使用 Rust 1.95.0。在仓库根目录双击 **一键构建.cmd**。也可以在 PowerShell 中执行以下命令。已有完整依赖缓存时可加 `-Offline`。

```powershell
$env:XGAME_NO_PAUSE = '1'
& '.\一键构建.cmd'
if ($LASTEXITCODE) { throw '构建失败，请检查日志' }
& '.\dist\XGC\Play-XGame.cmd'
```

| 需要做什么 | 入口 |
|---|---|
| 玩示例游戏 | 双击 `dist\Games\XGame-Windows\XGame.exe`，保留同目录的 `XGame.xgpak` |
| 查看随包项目 | 迁移期间 `Open-Editor.cmd` 暂不可用。用本分支的 `xgc-editor PATH` 查看准备好的工程副本 |
| 检查项目 | `dist\XGC\xgc.exe check dist\XGC\projects\XGame` |
| 连接 MCP | `dist\XGC\xgc.exe mcp --project dist\XGC\projects\XGame`，调用原生插件另需明确授权 |
| 核对发布回执 | `dist\XGC\release.json`，记录程序、插件和回放结果 |

分发游戏只复制 `dist\Games\XGame-Windows` 中的两个文件。其他工程可用[独立导出](xgc/docs/user-guide.md#导出-windows-独立游戏)。开发者使用完整的 `dist\XGC`。一键构建加 `-PublisherKey <仓库外的私钥文件>` 时，会同时签发示例资源包与工具包中的开发用运行清单。未传密钥时不签发。验签命令见[用户指南](xgc/docs/user-guide.md#95-发布者签名)。

## 编辑项目源码

在仓库根目录执行下列命令。第一次会从 [项目模板](projects/XGame/project.xgc.in) 生成 `project.xgc`，并绑定[原生行为插件](xgc/examples/behaviors-plugin/README.md)。再次准备会更新插件，已有项目的其他字段保留。

已有第 4 版清单时，先按[升级工程与重建游戏包](xgc/docs/user-guide.md#升级工程与重建游戏包)保留作者修改并补齐游戏身份。玩家进度的位置见[用户数据与存档](xgc/docs/user-guide.md#用户数据与存档)。

```powershell
& '.\一键构建.cmd' -PrepareProject
if ($LASTEXITCODE) { throw '插件准备失败' }
cargo run --manifest-path xgc/Cargo.toml --locked -p xgc-editor -- --headless projects/XGame
```

只授权自己核实过的构建。项目清单包含本机 DLL 摘要，不能直接提交。修改需要共享的清单字段时，同步修改模板并保留两个摘要占位符。新增内容文件须登记到 [files.txt](projects/XGame/files.txt)。编辑发布副本不会改动源码。

## 开发和验证

- [运行流程](FLOW.md)与[开发约定](AGENTS.md)
- [命令、协议和数据格式](xgc/docs/reference.md)与[使用指南](xgc/docs/user-guide.md)
- [原生包回滚](xgc/acceptance/m6-real/README.md#原生签名包隔离回滚)和[阶段状态](ROADMAP.md)
- [文档索引](Docs/README.md)
