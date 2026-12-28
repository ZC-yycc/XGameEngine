# XGame Core（XGC）开发指南

引擎代码位于 [xgc](xgc/AGENTS.md)。变更前同时阅读该目录的模块边界和测试约定。

## 必读文档（按顺序）

1. `ROADMAP.md` — 阶段状态总表（先看「整体路线图」；只记状态，不记理由）
2. `Docs/差距分析.md` — 与 Unity/UE/Godot 的能力差距 + **优先级排序**（唯一优先级真相源）
3. `Docs/决策记录.md` — **改任何子系统之前先查这里**：不可推翻的约束、踩过的坑、实测数据
4. `Docs/架构收敛约定.md` — **迁移 / 重构的硬规则**：不做兼容层，旧实现同 PR 拆除
5. `FLOW.md` — 运行流程（启动 / 每帧 / 构建 / 数据流 / 关键文件速查）

需要查“当时为什么这样选”时再看历史档案（冻结，不描述现状）：
[`Docs/历史/README.md`](Docs/历史/README.md)。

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

在仓库根目录执行。工具链与 CI 一致，使用 Rust 1.95.0，缓存完整时可加 `--offline`。迁移回归从冻结标签取样，浅克隆先按[产品切换](Docs/决策记录.md#产品切换)准备数据。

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

- **注释与文档写中文**，且遵循本仓库的风格：解释"为什么"而不是"是什么"；重要的取舍、别推翻的决策要写明理由（参考 `Docs/历史/PLAN.md` 各轮的「刻意的取舍」小节）。
- 回归测试必须先证明它在旧实现下会红（仓库惯例，见 `Docs/历史/PLAN.md` 第十节）。
- 性能改动"先量后改"，量数据写进记录。
- clippy 0 警告是硬要求。
- `一键构建.cmd` 保持 ASCII-only（cmd.exe GBK 解码问题）。

- 新增或修改玩家可见文本，同步提供简体中文、繁體中文、English、日本語、한국어、Русский，沿用项目的语言选择和本地化机制。新项目提供语言切换、偏好保存，并检查六种语言的字形与排版。
- 编辑器 UI 复用现有主题、控件和矢量图标。改 UI 后通过 `xgc-editor --ui-shot <PNG> --ui-size WxH` 截图自检，至少检查 1280 / 1440 / 1920 三档，必要时放大并按行量像素。只读检查不得改写项目。
- 不得在主线恢复冻结引擎、工程、插件或运行时双读。项目清单模板和插件描述随源码入库，生成清单、DLL、授权与发布包留在本机。

## 项目布局

- [xgc/crates](xgc/crates) 存放引擎与工具。模块边界和测试入口见 [xgc/AGENTS.md](xgc/AGENTS.md)。
- [projects/XGame](projects/XGame) 是 XGC 原生项目。[行为插件](xgc/examples/behaviors-plugin) 使用独立锁文件。
- [tools](tools) 存放一键构建、门禁和冻结输入提取工具。工作流见 [.github/workflows](.github/workflows)。
- [xgc/acceptance](xgc/acceptance/README.md) 存放验收与复核入口。

### 文档分工（新增内容只写一遍）

- **能力状态** → `ROADMAP.md`（只写阶段 / 勾选 + 链接，不写理由）
- **不可推翻的约束 / 踩过的坑 / 实测数据** → `Docs/决策记录.md`
- **差距与优先级** → `Docs/差距分析.md`（唯一排序真相源）
- **"当时为什么这样做"** → `Docs/历史/PLAN.md`（冻结，允许过时）
- **用户怎么用** → `README.md`；**运行流程** → `FLOW.md`；**脚本 API** → `Docs/脚本API.md`
- **文档怎么放 / 怎么改** → `Docs/文档规范.md`；**文档总索引** → `Docs/README.md`

发现同一件事在两处出现，删掉旧的那处并留链接，别让两份一起漂移。
