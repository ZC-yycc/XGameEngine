# XGame Core（XGC）开发指南

> **体裁为仓库规则。** 适用于整个仓库。修改 `xgc/` 时再查 [xgc/AGENTS.md](xgc/AGENTS.md)，它只补充模块分工与验证。文档职责见[总索引](Docs/README.md)。

## 按任务阅读

先确认用户目标、当前分支、工作树和已有修改。只读下表命中的章节，按依赖扩展。历史勾选、旧截图和其他分支的能力不能替代当前检出的证据。

| 任务 | 查阅入口 |
|---|---|
| 继续 Goal | [路线图](ROADMAP.md)中本线当前项与证据。需要选下一项时查[优先级](Docs/差距分析.md)。Editor 按[重构计划](xgc/acceptance/m3-mouse/编辑器框架重构.md)对应 UI 编号执行 |
| 修改子系统 | 先查[决策记录](Docs/决策记录.md)中相关约束和[对应模块](xgc/AGENTS.md#按任务查源码)。跨模块时查[运行流程](FLOW.md)，迁移时执行[收敛约定](Docs/架构收敛约定.md) |
| 构建、验收或改文档 | 分别查[构建入口](README.md)、[对应验收项](xgc/acceptance/README.md)、[文档维护](Docs/README.md#维护规则) |

## 编辑器与游戏运行时边界（硬规则）

- Editor 只服务创作者。个人偏好归 `Preferences`，工程默认值归 `Project Settings`。游戏内设置、暂停菜单和存读档由 Runtime 实现。Play 期间也禁止在编辑器工具栏、菜单、窗口或快捷键中添加玩家入口。Game 视图可显示游戏自身绘制的 UI。
- 编辑器内置界面和反馈只用英语，语言选择仅 `English`。保留作者内容原文和多语言字形。仅 VR 项目的玩家文本要求同步简中、繁中、英、日、韩、俄六语，沿用语言偏好机制并复核排版。
- 新增、修改或评审界面先应用 `$ui-design-standards` 的 17 条原则，交付前复核。复用当前框架的主题、控件和矢量图标，换框架时只继承设计与可独立使用的资源。改编辑器 UI 后用 `xgc-editor --ui-shot <PNG> --ui-size WxH` 检查 1280、1440、1920 三档，必要时逐行量像素。只读操作不得改项目。

## 引擎核心与编辑器并行开发

- Core 和 Editor 各用独立会话、分支和工作树。各自管理目标，只更新[路线图](ROADMAP.md)自己的段落。不能替另一线启停或宣告完成。
- 开工用 `git worktree list --porcelain`、`git rev-parse --show-toplevel`、`git status -sb -uall`、`git rev-parse HEAD` 和 `git ls-remote origin refs/heads/master` 核对路径、分支、改动与基点。新树优先放同级目录。`outputs/` 下可能有其他工作树，禁止跨树修改、清理、暂存、切分支、重置或重写历史。
- 按[模块分工](xgc/AGENTS.md#并行开发的模块分工)单方写入。共享变更在双方可读的提交或 PR 写明路径、符号、使用方、起始 SHA、接手方、目标和验证命令。交出方暂停该范围，接手方一次改完定义、调用和测试，交还结果 SHA。未确认时保持原归属，继续无关任务。仅一线工作且确认无并发修改时，可承担所需跨模块变更并记录路径和回归。
- 隔离[构建、数据与同机测量](tools/README.md#同机验证互斥)。Core 可独立交付。Editor 按[四个同步点](xgc/acceptance/m3-mouse/编辑器框架重构.md#四个同步点)吸收已验主线，破坏性接口变化提前同步。未完成的 UI 迁移不得进入 Core 或主线。
- 交付方在自己的干净候选树比对共同祖先到两端的文件交集和接口语义，按清单重算锁文件。记录两端 SHA、冲突处置和回归结果。目标前移后重验受影响项。不得强推、整文件覆盖另一线变更或丢弃用户修改。

## 破坏性演进（硬规则）

**当前尚未正式发布，不兼容旧数据和旧格式。** 同一职责只允许一套框架、实现和元数据。先拆旧再接新，同一 PR 改完所有调用点。禁止并存、兼容层、回退开关、双读双写和自动迁移。

旧数据无用就删除，仍需的内容按当前格式直接重写或重新生成。只保留仓库外依赖的身份与接口语义。按[收敛约定](Docs/架构收敛约定.md)验证，兼容基线只许降。

## 任务收尾约定

- 注释和文档写中文。修复前用回归复现并确认原因，修复后验证通过。性能先量后改，按[预算](xgc/acceptance/README.md)同机复测，实测写入[决策记录](Docs/决策记录.md)。Clippy 零警告。
- `一键构建.cmd` 仅用 ASCII。提交清单模板和插件描述，生成清单、DLL、授权与发布包留在本机。构建、测试、验收只用当前检出的原生数据。
- 每次任务结束按路径提交并推送自己的分支，核对远端。报告任务、分支、已验提交、主线基点、待交接项和下一步。分开说明测试、合入和发布结果，受阻时如实列出未通过项。推送文档不授权合入其他分支或发布。

## 常用命令

从仓库根执行，Rust 1.95.0 与 [CI](.github/workflows/xgc.yml) 一致。缓存齐全时 Cargo 可加 `--offline`。同机并行执行前按[互斥步骤](tools/README.md#同机验证互斥)选择模式。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo check --manifest-path xgc/Cargo.toml --locked --workspace --all-targets
cargo fmt --manifest-path xgc/Cargo.toml --all --check
cargo clippy --manifest-path xgc/Cargo.toml --locked --workspace --all-targets -- -D warnings
cargo run --manifest-path xgc/Cargo.toml --locked -q -p xgc-xtask -- check
cargo test --manifest-path xgc/Cargo.toml --locked --workspace --all-targets
powershell -File tools/check-docs.ps1 -Enforce
powershell -File tools/check-no-compat.ps1 -Enforce
python -B -X utf8 tools/test-cutover.py
powershell -File tools/test-release.ps1
```
