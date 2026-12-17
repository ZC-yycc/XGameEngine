# XGC 文档索引

> **定位与读者**：本目录是 XGC（XGame Core，独立 workspace `xgc/`）的**用户文档集**：面向使用/迁移/验收 XGC 的开发者、脚本作者与割接验收人。这里不重复 [CUTOVER.md](../CUTOVER.md) 的逐轮流水账，也不复制 [README.md](../README.md) 的全部命令；每篇只负责一个问题域，冲突时以源码/实测与 lead 收口后的 CUTOVER 为准。**状态提醒**：XGC 割接尚未最终收口，`xgc/STATUS.md` 与 `xgc/README.md` 里的测试数、类型数、工具数可能停留在旧切片；本文档中的数字已尽量按 2026-12-17 实测/源码核对并注明差异，未验收项一律标“待验收/以 CUTOVER 为准”。

---

## 四篇文档怎么选

| 文档 | 面向谁 | 解决什么问题 | 先读哪节 |
|---|---|---|---|
| [user-guide.md](user-guide.md) | 第一次上手 XGC 的开发者；在 Windows 上构建、跑编辑器/播放器/CLI/MCP 的人 | 环境与构建（MSVC、`--locked --offline`、串行测试）、`xgc check`、编辑器/独立游戏/播放器/CLI/MCP 的日常用法、项目目录与格式版本、示例与验收演练入口、退出码、常见错误、测试与打包；以及“为什么没有运行时旧格式兼容/默认资产”等设计取舍 | §1–§4 上手；§7–§8 打包与测试；§9–§10 排错与取舍 |
| [reference.md](reference.md) | 要写工具/集成/验收脚本的人；对照契约、字段名、退出码的开发者 | CLI 子命令/参数/退出码实测表；MCP/JSON-RPC 工具面（工具数、关键 JSON 字段、错误语义、契约稳定性）；磁盘格式版本与只读边界；`guid://` 与项目相对路径；实体 ID 跨进程语义；脚本 API 清单与文档指针；验收门禁与已知限制 | §1 CLI；§3 MCP/JSON-RPC；§4 格式/ID/资产；§5 脚本；§7 门禁/已知限制 |
| [migration-guide.md](migration-guide.md) | 要把旧 XGameEngine 项目、旧版 XGC 原生项目或旧 Rust 行为组件迁入 XGC 的人；负责冻结/发布/回滚演练的验收人 | 一次性迁移流程（`migrate --dry-run` / 正式 / `--plugin-map` / `check` / `verify-migration`）、组件与脚本映射及限制、Lua 审计口径、实体 ID 与 `entity-id-map.json`、原生 v1–v3→v4 升级、预制体/变体、冻结/发布/回滚现状与建议步骤、禁止运行时兼容层与离线一次性边界 | §2 迁移流程；§3 组件映射；§4 Lua 审计；§8 冻结/发布/回滚；§10 原则 |
| [README.md](README.md)（本篇） | 所有人 | 导航：每篇面向谁、不覆盖什么、哪些结论待收口、文档维护约定 | 本节 + §3 |

**推荐路径：**
- 只想先跑起来 → [user-guide.md](user-guide.md) §1–§5。
- 要接 MCP/写自动化 → [reference.md](reference.md) §3 + §4。
- 要搬旧项目 → [migration-guide.md](migration-guide.md) §1–§5。
- 要签字/验收/回滚 → [user-guide.md](user-guide.md) §8、[reference.md](reference.md) §7、[migration-guide.md](migration-guide.md) §8–§9，并对照 [CUTOVER.md](../CUTOVER.md) 与 [acceptance/README.md](../acceptance/README.md)。

---

## 周边真相源（不要在本目录抄第二份）

- **验收状态与逐轮证据**：[xgc/CUTOVER.md](../CUTOVER.md)（含 10 行门槛矩阵、迁移/预制体/MCP/打包/性能分档记录、"待验收"声明）；[xgc/STATUS.md](../STATUS.md) 是历史日志，不是现状入口。
- **仓库总览与旧端用法**：[xgc/README.md](../README.md)、[根 README.md](../../README.md)；旧引擎文档在 [Docs/README.md](../../Docs/README.md)。
- **验收参考与回放**：[xgc/acceptance/README.md](../acceptance/README.md)、[trace.txt](../acceptance/trace.txt)、`acceptance/frame-*.png`、[m2-course/README.md](../acceptance/m2-course/README.md)（三关 10 分 21 秒回放、`verify.ps1`）。
- **框架设计与割接门槛**：[Docs/引擎框架设计.md](../../Docs/引擎框架设计.md) §15.5（第 6 条“文档交付”即本目录的来源）、§15.6、§15.7；[Docs/架构收敛约定.md](../../Docs/架构收敛约定.md)（反兼容层硬规则）。
- **工作区约束**：[xgc/AGENTS.md](../AGENTS.md)（模块职责、入口文件、串行/离线约定）、[根 AGENTS.md](../../AGENTS.md)（文档分工、任务收尾）。
- **CI**：[.github/workflows/xgc.yml](../../.github/workflows/xgc.yml)（`--locked`；Windows；CPU 测试；fmt/clippy/xtask/CLI 冒烟；不跑 GPU 测试/基准）。
- **脚本 API 契约**：XGC 当前没有 `--export-script-api`；旧端 [Docs/脚本API.md](../../Docs/脚本API.md) 只是旧名口径（182 个旧全局名）。XGC 的实际绑定与迁移审计见 [migration-guide.md](migration-guide.md) §4 与 [reference.md](reference.md) §5。

---

## 覆盖边界（诚实说明）

- 本目录是 **M6 文档交付**：用户指南、参考、迁移指南、索引。它**不**替代 CUTOVER 的验收证据；性能分档、冻结/发布/回滚、独立真实项目等状态已由 2026-12-18 复验纪要收口，仍以 [CUTOVER.md](../CUTOVER.md) 为准。
- **收口后核对到的数字/差异**：
  - `xgc plan`：实测 **15 个系统 / 11 批 + 宿主**；CUTOVER 旧段写 16 系统/12 批，README 写 15 系统；复验纪要已记 15/11。
  - `xgc schema`：实测 **31 个内建类型 / 81,618 字节**（含结尾换行；JSON 语义 28,661 字节）；CUTOVER 记 81,617 字节（不含末尾换行）、README 写 30 类型/38,848 字节（旧切片）；口径已在 [reference.md](reference.md) §4.1 说明。
  - MCP/JSON-RPC：旧记录 22；M3 前实测 23；M3 落地后重建 debug 并复测 `tools/list` 为 **24 项**（含 `edit_plan_prefab_revert`）；以 `tools/list` 实测为准（见 [reference.md](reference.md) §3.1）。
  - 测试数：2026-12-17 基线 228 目标 / 1,159 通过 / 30 忽略；2026-12-18 收口全量见 CUTOVER 复验纪要；STATUS/README 的 626 通过 / 1 忽略为历史切片；文档不写死“当前测试数”，以实跑为准。
  - `xgc/acceptance/` 仍没有 `env.json` / `showcase.json`（旧参考集 README 引用）；`m1/`、`m6-real/`、`real-project/` 已是 2026-12-17/18 收口的已提交验收证据。
- 文档中的“实测”均指 2026-12-17 至 12-18 在 `E:\GitHubClone\XGameEngine` 用 debug 版 `xgc/target/debug/xgc.exe` 与 `xgc/target/debug/xgc-editor.exe` 所得；release 版旧二进制不要用于核对新行为。MCP 工具数 24；若再增 transform 计划可能到 25，引用时附 `tools/list` 实测。
- **仍开放/未达（不伪造通过）**：S1 50k 60 fps/6.7 ms 未达（中位 44.6 ms）、S2 中位 32.7 ms vs 6.7 ms、S4 host/script 70.1/70.1 ms vs 6.7/0.5 ms、S5 p99 4.72 ms（2 worker 4.03 ms）vs ≤4 ms（内存 0.84 GiB 已达标）；M3 结构性 Apply、视口变换无头等价、变体 Apply/结构覆盖/嵌套实例；M6 G1 cooked 音频闭包、G2 编辑器无头/截图、G3 严格 parity 内部线（0.0190%/0.0128% vs 0.01%）；旧参考集同机 `env.json`/`showcase.json`；M1 200 行正文 token 目标无本机 tokenizer；"默认资产"成文决策（仓库内未找到，仅有 S5 样本路径线索，见 user-guide §10）。

---

## 收口状态（2026-12-18 01:15）

1. 根 [Docs/README.md](../../Docs/README.md) 已增加“XGC 文档”入口；根 [README.md](../../README.md) 已增加 XGC 入口与现状口径提示；[xgc/README.md](../README.md) 顶部已加“现状以 CUTOVER/STATUS/docs 为准”的口径指向。
2. [CUTOVER.md](../CUTOVER.md) 末尾已追加“2026-12-18 M1–M6 复验纪要”：M1 第 9 项 r2 干净回执（24/24、exit 0、正文 7,699 B）、M3 整树 Revert 三入口、M4 182/182 审计、M5 S2/S4/S5 测量与未达项、M6 LanternHarbor 独立真实项目 + 冻结/发布/回滚演练、M0 复核、门禁、提交与推送；顶部“未完成”结论**保留**。
3. 历史段中的 22 项工具、16/12 系统批、180/2/2 等由复验纪要标注为历史快照，不回改原文；`xgc/docs/` 四篇文档入口已写入 CUTOVER 复验纪要。
4. M3 最终工具数为 24（无 transform 计划）；若后续新增工具，重跑 `tools/list` 并同步 [reference.md](reference.md) §3.1、[migration-guide.md](migration-guide.md) §7 与本节。

---

## 维护约定（给后续改 XGC 文档的人）

- **一个事实只写一处**：状态/证据 → CUTOVER；能力与命令 → 本目录；旧端用户用法 → 根 README；模块职责 → [xgc/AGENTS.md](../AGENTS.md)。发现重复先删旧处留链接。
- **数字要有出处**：命令/退出码/字段名/格式版本/工具数来自源码或实测；不能确认的标“以 CUTOVER 为准/待验收”。不要照抄旧切片数字；改完 `cargo`/CLI 后顺手核对本目录。
- **链接**：本目录内用相对链接（如 [reference.md](reference.md)）；指向上级用 `../CUTOVER.md` 等；不要写绝对路径或盘符。文档门禁 `tools/check-docs.ps1 -Enforce` 当前只扫根文档与 `Docs/`，`xgc/docs/` 的链接靠维护者自查（本轮已核对，命令记录在 `tmp/xgc-m6-docs/`）。
- **语言与取舍**：中文；解释“为什么”而不是罗列；新增“待验收”项必须显式标注；不复制 CUTOVER 的逐轮流水账。
- **临时取证**：`tmp/xgc-m6-docs/` 只是本轮 M6 工作目录（映射、迁移副本、文档门禁日志、链接核对脚本），**不入库**；`xgc/acceptance/` 的证据按 acceptance README 重新生成。
