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
