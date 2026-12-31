# XGame Core（XGC）开发指南

> **体裁为开发指南。** 本文规定仓库级开发与交付要求。引擎代码位于 [xgc](xgc/AGENTS.md)，变更前同时阅读该目录的模块边界和测试约定。用户操作见[使用指南](README.md)。

## 必读文档（按顺序）

1. `ROADMAP.md` — 阶段状态总表（先看「整体路线图」；只记状态，不记理由）
2. `Docs/差距分析.md` — 与 Unity/UE/Godot 的能力差距 + **优先级排序**（唯一优先级真相源）
3. `Docs/决策记录.md` — **改任何子系统之前先查这里**：不可推翻的约束、踩过的坑、实测数据
4. `Docs/架构收敛约定.md` — **迁移 / 重构的硬规则**：不做兼容层，旧实现同 PR 拆除
5. `FLOW.md` — 运行流程（启动 / 每帧 / 构建 / 数据流 / 关键文件速查）

现行约束及其理由见[决策记录](Docs/决策记录.md)。需要追溯当时的设计、样例快照或验收原件时，按[文档规范 §8](Docs/文档规范.md#8-查阅-git-历史)只读查阅 Git 历史。

## 编辑器与游戏运行时边界（硬规则）

新增、移植或评审功能前，先确定使用者和运行位置。后续会话与所有 AI 代理都要遵守此约定。

- **Editor 面向创作者。** 编辑器负责工程和内容制作、预览、调试与构建。个人工具偏好归 `Preferences`，工程默认参数归 `Project Settings`。
- **Runtime 面向玩家。** 玩家设置（`Game Settings`）、暂停菜单、存读档界面等由游戏内 UI 面板实现。禁止将它们做成编辑器工具栏按钮、菜单项、停靠页、对话框或专用快捷键，Play 期间同样适用。Game 视图可以呈现游戏自身绘制的 UI。
- 参考截图、功能清单和已有实现都要先按此边界筛选。参见 [XGC 模块与验收要求](xgc/AGENTS.md#编辑器与运行时的实现和验收)。

## 引擎核心与编辑器并行开发

两个 Goal 分别在独立会话、独立分支和独立 Git worktree 工作。Core 负责引擎核心优化，Editor 负责编辑器 UI。各自从已确认的基点开始，`master` 只接收已验变更。两个 Goal 不互相启动、暂停或宣告完成。只有一个 Goal 在工作时也要保护另一工作树及交接中的接口。

### 开工与文件归属

1. 先运行 `git worktree list --porcelain`、`git rev-parse --show-toplevel`、`git status -sb -uall`、`git rev-parse HEAD` 和 `git ls-remote origin refs/heads/master`，核对角色、绝对路径、分支、基点和已有改动。新工作树优先使用同级目录。已有工作树可能位于另一树的 `outputs/` 下，禁止跨树递归写入、清理、切分支、重置、暂存或重写历史。只在自己的树按路径提交。
2. 按[模块分工](xgc/AGENTS.md#并行开发的模块分工)确定唯一写入方。要改共享接口时，先在自己的任务回执列出文件、符号、目标行为、使用方、验证命令与基点。由归属方一次改完定义、受影响的调用点和测试，再交付可获取的提交。另一方只消费已核实的提交，未经交接不在另一分支重复实现。接口尚未交付时推进其他独立工作。
3. 同一文件确需交接时，在双方可读的提交或 PR 中明确路径、接手方、起始 SHA、结束条件和验证结果。交出方暂停该范围的写入，接手方提交后交回结果 SHA。两线活跃时未确认就保持原归属。只有一线在执行且确认没有并发修改时，由当前任务承担所需的跨模块职责，记录涉及的路径和回归，供另一线接续。锁文件按清单重算，禁止整份选用一侧覆盖另一侧依赖。
4. 每个 Goal 只更新 [ROADMAP](ROADMAP.md) 自己的段落，按[文档分工](#文档分工新增内容只写一遍)维护对应记录。每批报告角色、任务、工作分支、已验提交、已吸收的主线 SHA、未交接项与下一步。区分工作分支验证、主线合入和发布验收。另一条线的提交数、测试和进度不折算为本线完成度。

### 构建与测量隔离

- 各树独用自己的 `xgc/target`、`dist/`、`tmp/`、`outputs/`、项目副本、插件、授权及日志。开工检查继承的 `CARGO_TARGET_DIR`、`XGC_*_EXE`、导出与夹具路径，不能指向另一树。一键构建显式选用本树目标目录。不得共享可写工程或跨树复用可执行文件。
- 实窗和回放用独立的进程环境，将测试用 `LOCALAPPDATA`（非 Windows 同时设置 `XDG_STATE_HOME`、`XDG_DATA_HOME`）指向各树独立临时目录，隔离布局、最近工程、试玩和存档。仅对受测进程设置，结束后恢复。正式个人配置和原工程不作为写入夹具。
- 同机的轻量构建和 CPU 测试可并行。GPU 测试、原生鼠标、窗口自动化及独占设备测试相互串行。正式性能、内存和上屏采集独占整机，另一 Goal 暂停构建、测试与其他高负载任务，仍可读写源码。用[同机互斥步骤](xgc/AGENTS.md#同机验证互斥)覆盖两个工作树，单进程的 `RUST_TEST_THREADS=1` 不能隔离另一个进程。争用或后台负载污染的样本作废。

### 同步与交付

各线按批提交并推送自己的工作分支。Core 可独立向主线交付已验优化。Editor 在[四个同步点](xgc/acceptance/m3-mouse/编辑器框架重构.md#四个同步点)核对并吸收主线，接口破坏性变更提前触发同步。禁止把未完成的编辑器迁移合入 Core 或主线。每次同步先确认两端 SHA 和共同祖先，用 `git diff --name-only <共同祖先> <各端提交>` 找交集，检查接口语义及基线，即使文本自动合并也要复验。不能解决的冲突只阻塞相关工作，保留双方提交，不强推、不丢弃用户修改。

集成由本次交付方在自己的干净候选树完成。记录输入 SHA、冲突解决、回归结果和远端核对。目标分支前移时重新检查受影响项，按[收敛约定](Docs/架构收敛约定.md)一次合入完整替换。授权范围按本次任务判断，推送文档不授权合入其他分支或发布。

## 反兼容层约定（硬规则）

**迁移 = 替换 + 拆除。不允许为了兼容旧框架让两套实现并行。**

- 一个概念只许一个类型 / 一个真相源；出现 `Foo` + `FooV2`、`Scene` + `SceneV2` 这类
  双类型，视为迁移未完成，PR 不合并。
- 旧类型 / 旧文件 / 旧测试 / 旧文档和新实现**同一个 PR 删除**；禁止 `#[deprecated]`
  别名、`#[serde(alias)]`、`#[allow(dead_code)]` 保留、"暂时保留"注释。
- 数据文件一次性重写（脚本跑完即删），禁止运行时双读 / 双写 / 自动迁移。
- 磁盘格式、插件 ABI、内部类型、编辑器状态模型、schema 生成方式**允许一次性破坏**；
  版本号上调、旧插件拒载是正常操作。
- 只有被仓库外引用的契约才保留：`guid://` 身份、实体 ID 跨进程语义、MCP/CLI 的 JSON
  字段名与退出码、脚本 API 名字。保留契约，替换实现。
- 改完跑 `tools/check-no-compat.ps1 -Enforce`（基线只许降，不许升）；新增命中项必须在 PR 里解释或删除。
- 完整规则、判断流程、反例库、PR 清单见 `Docs/架构收敛约定.md`。

## 常用命令

在仓库根目录执行。工具链与 CI 一致，使用 Rust 1.95.0，缓存完整时可加 `--offline`。CI 和本地测试都只使用当前检出的原生数据。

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

构建、准备源码项目与启动见 [README](README.md)。执行依赖工作目录的示例或验收脚本时按 [XGC 指南](xgc/AGENTS.md) 先进入 `xgc`。

## 任务收尾约定

- 每次任务完成后必须提交改动并推送到远端；仅保留本地改动或本地 commit 不算完成交付。
- 验证、发布或推送遇到阻塞时如实记录结果与未完成项，不把代码已推送等同于发布验收通过。

## 代码风格约定

- **注释与文档写中文**，解释设计理由，写明重要取舍与不可推翻的约束。
- 回归测试必须先在修复前的实现上证明会失败，确认失败原因后再修复并验证通过。
- 性能改动先量后改，实测数据写进记录。现行性能预算见 [XGC 验收入口](xgc/acceptance/README.md)。
- clippy 0 警告是硬要求。
- `一键构建.cmd` 保持 ASCII-only（cmd.exe GBK 解码问题）。

- XGC 编辑器的 `Preferences → Language` 暂时只提供 `English`。编辑器自带菜单、面板、提示及错误反馈用英语。节点名、工程名、资源名、插件说明和游戏文本保留作者输入的原文与多语言字形支持。只有 VR 游戏项目要求同步六语。
- 编辑器 UI 复用现有主题、控件和矢量图标。改 UI 后通过 `xgc-editor --ui-shot <PNG> --ui-size WxH` 截图自检，至少检查 1280 / 1440 / 1920 三档，必要时放大并按行量像素。只读检查不得改写项目。
- 不得在主线恢复已拆除的引擎、工程、插件或运行时双读。项目清单模板和插件描述随源码入库，生成清单、DLL、授权与发布包留在本机。

## 项目布局

- [xgc/crates](xgc/crates) 存放引擎与工具。模块边界和测试入口见 [xgc/AGENTS.md](xgc/AGENTS.md)。
- [projects/XGame](projects/XGame) 是 XGC 原生项目。[行为插件](xgc/examples/behaviors-plugin) 使用独立锁文件。
- [tools](tools) 存放一键构建、发布验证和门禁工具。工作流见 [.github/workflows](.github/workflows)。
- [xgc/acceptance](xgc/acceptance/README.md) 存放验收与复核入口。

### 文档分工（新增内容只写一遍）

- **能力状态** → `ROADMAP.md`（只写阶段 / 勾选 + 链接，不写理由）
- **不可推翻的约束 / 踩过的坑 / 实测数据** → `Docs/决策记录.md`
- **差距与优先级** → `Docs/差距分析.md`（唯一排序真相源）
- **历史设计与实测原件** → Git 历史，仅供追溯
- **用户怎么用** → `README.md`；**运行流程** → `FLOW.md`；**脚本 API** → `Docs/脚本API.md`
- **文档怎么放 / 怎么改** → `Docs/文档规范.md`；**文档总索引** → `Docs/README.md`

发现同一件事在两处出现，删掉旧的那处并留链接，别让两份一起漂移。
