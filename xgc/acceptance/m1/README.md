# M1 第 9 项验收（r2）：独立执行 Agent + 严格中继/验收

> 结论：**PASS**。独立 Codex CLI 进程按题面真实完成 24/24 个业务 MCP 调用，0 次被拒；严格独立验收器 56/56 检查通过、退出码 0。证据在 `tmp/xgc-m1-acceptance-r2/`（174 MB，含原始请求/回包/审计/事件/两次失败试次）；本目录是可复跑工具与题面，未改根 `xgc/acceptance/README.md`、未改引擎源码/`xgc/CUTOVER.md`、未 commit/push。

## 1. 本轮结果（全部来自 `tmp/xgc-m1-acceptance-r2/verification.json` 与原始日志）

| 项 | 实测 |
|---|---|
| 严格验收 | `passed=true`，`exit_code=0`，56 checks / 0 failed（`verify.py --mode independent`） |
| 业务调用 | 转发 **24**、提交 **24**、被拒 **0**；xgc 侧实际收到 24 个 `tools/call` + 1 次 initialize 预载种子；逐条按序与回执/审计对账 |
| 工具分布 | `edit_plan`2、`edit_apply`2、`world_query`11（10 页×1000 行 + 1 次 200 行样本）、`world_get`6、`world_digest`1、`sim_run`1、`sim_replay`1 |
| 世界终态 | 实体 1000→10000，`revision=3`，`next_entity_id=10001`；实体 revision 分布 `{1:900, 2:9000, 3:100}`；`state_hash` = `cab4e7e253d8a006`（与 `world_digest`、oracle 复算一致） |
| 列式查询 | 10 页 × 1000 行 × 4 字段 + 实体 ID = **50,000** 字段格；每页首/末 ID 1..1000…9001..10000；`next_offset` 末页 null |
| 200 行样本 | 正文 **7,699 B**（=7,699 字符）/ 整条 JSON-RPC 行 **8,653 B**；正文 sha256 归一化后与 oracle 逐字节一致（`bc3c19fc…`） |
| 预览/回放 | 60 帧、61 检查点、61 个互异哈希；6 个 watch ID 各 61 个值；`trace_id=tr-0`；`sim_replay` `matched=true`、`frames_run=60`、`first_divergence=null` |
| 耗时（中继原始 `elapsed_ms`） | spawn plan 1141 ms / apply 422 ms；edit plan 16 ms / apply 31 ms；10 页 15–32 ms；200 行样本 16 ms；`sim_run` 140 ms；`sim_replay` 78 ms；`world_get`/`digest` 0 ms；中继墙钟 **83.271 s**（00:15:15–00:16:39） |
| 执行 Agent 耗时/轮次/token | Codex 进程 PID 22784，线程 `01a284c5-da2e-7771-9f2a-25800c4b1c30`，`gpt-6.3-astra` / reasoning `high`；00:11:26–00:18:20，**413.531 s**，1 turn，5 条 agent 消息，12 条命令，0 次原生 file_change（补丁经 shell `apply_patch`）；token：input 850,121 / cached 782,965 / output 7,950 / reasoning 542；relay 启动前约 3.5 分钟用于读题与写驱动脚本 |
| 旧参考 200 行 | 旧 5,973 B / 2,770 token **未复现**（详见 §4）；不把 7,699 写成 5,973 |

200 行正文口径：`offset=0, limit=200, format=compact, include_defaults=false`，`select` 顺序 `core.transform:position, core.transform:scale, core.name:value, core.velocity:linear`，每行首列实体 ID。历史试次与本轮的种子和投影顺序无法逐项对齐。2026-12-21 的离线计量和复跑方式见 §6。

## 2. 证据与回执路径

- 验收回执：`tmp/xgc-m1-acceptance-r2/verification.json`（`generated_at=2026-12-18T00:25:13+0800`；`checks` 全表；`executor`/`evidence`/`counts`/`world`/`query`/`timings`/`body_200_rows`）
- 成功独立试次：`tmp/xgc-m1-acceptance-r2/independent/run/`
  - `trial_state.json`、`codex_events.jsonl`（Codex `--json` 全事件）、`codex_stderr.log`、`last_message.txt`、`codex_home/`（仅 auth + 最小 config）
  - `audit/relay_audit.jsonl`（逐调用审计，24 转发 + 0 拒）、`audit/relay_summary.json`、`audit/tap.jsonl`（原始 JSON-RPC 双向报文）、`audit/relay_server_stderr.log`、`audit/relay_control.json`、`audit/seed_preload.json`
  - `workspace/TASK.md`、`workspace/out/`（`executor.py`、`business.py`、`01..24-*.json` 原始回包、`schemas.json`、`submission.json`、`verify.py`、`receipts.json`、`stderr.log`）
- 失败试次 1（沙箱策略拒绝，0/24）：`tmp/xgc-m1-acceptance-r2/independent/run-sandbox-blocked/`（含 `trial_state.json`、`codex_events.jsonl`、`codex_stderr.log`、`last_message.txt`、`audit/`、`workspace/`）
- 失败试次 2（中继阶段判断 bug，4/24）：`tmp/xgc-m1-acceptance-r2/independent/run-relay-bug/`（同上；审计内 4 转发 + 1 `STAGE_VIOLATION` 拒绝，20 次剩余）
- 本地 oracle：`tmp/xgc-m1-acceptance-r2/oracle/oracle_expected.json`、`oracle_run.log`（独立 MCP 会话：预载种子 → 应用同两份计划 → 逐格复算 10 页/样本/6 get/digest → 60 帧复算 61 哈希与 watch → 回放）
- 本地自测（**不是独立试次**）：`tmp/xgc-m1-acceptance-r2/selftest/`、`selftest_final.log`；最近一次：正例 `positive_rc=0`，7 类拒绝（`world_snapshot`/`world_load` ×2 + 阶段 + 计划不符 + 预算耗尽），负例 `tampered_submission_rows_count rc=1`、`hidden_rejections rc=1`
- 构建/最终运行日志：`tmp/xgc-m1-acceptance-r2/build-release.log`、`verify_final.log`、`selftest_final.log`

## 3. 复跑命令（`E:\GitHubClone\XGameEngine`，Python 3.12 + 标准库）

```sh
# 0) Release 二进制（本轮 HEAD a49f5b8；cargo 用绝对路径，--locked --offline -j 1）
/c/Users/Administrator/.cargo/bin/cargo.exe build --release -p xgc --locked --offline -j 1
#    本轮构建产物：xgc/target/release/xgc.exe（15,970,816 B，sha256 2cada9a…，2026-12-17 23:33）

# 1) 固定种子（1000 实体，revision 1）与 oracle 复算（独立 MCP 会话）
python -X utf8 xgc/tools/m1/make_seed.py --out xgc/acceptance/m1/fixtures/seed_1000_v1.json
python -X utf8 xgc/acceptance/m1/oracle.py --xgc xgc/target/release/xgc.exe --seed xgc/acceptance/m1/fixtures/seed_1000_v1.json --out tmp/xgc-m1-acceptance-r2/oracle

# 2) 起独立执行 Agent（真实 Codex CLI 进程；自动重建独立 workspace、复制 TASK.md、最小 CODEX_HOME、拉起 codex 并等它按 TASK 自己启动中继）
#    TASK 里给执行者的中继连接命令：
#    python E:/GitHubClone/XGameEngine/xgc/tools/m1/relay.py --audit-dir .relay --workspace . --instance-id codex-r2
python -X utf8 xgc/tools/m1/run_trial.py --run-dir tmp/xgc-m1-acceptance-r2/independent/run --timeout 900
#    （run_trial 会清空并重建 --run-dir；重跑前请先备份本轮证据！）

# 3) 严格独立验收（退出码 0 才算通过）
python -X utf8 xgc/acceptance/m1/verify.py --mode independent
#    → out=tmp/xgc-m1-acceptance-r2/verification.json，passed=True，exit 0

# 4) 本地中继/验收器自测（正例 + 负例；不是独立试次）
python -X utf8 xgc/tools/m1/selftest.py
```

本轮命令与退出码：`cargo build --release -p xgc --locked --offline -j 1` → 0；`oracle.py` → 0；`run_trial.py --timeout 900` → 0（`codex_returncode=0`，`timed_out=false`）；`verify.py --mode independent` → **0**；`selftest.py` → 0（正例 0 / 两个负例 1）。

需 lead 另起独立 Agent 时：题面 `xgc/acceptance/m1/TASK.md`（sha256 `e599a9b41cc81c15…`），启动命令同上 `run_trial.py`（或手动 `codex exec -C <独立workspace> -s danger-full-access --skip-git-repo-check --json -m gpt-6.3-astra -c model_reasoning_effort=high -o last_message.txt -` 并把 TASK.md 作为 stdin）；中继路径 `E:/GitHubClone/XGameEngine/xgc/tools/m1/relay.py`，参数 `--audit-dir .relay --workspace . --instance-id <id>`；验收命令同上，输出目录用 `--run-dir` 指向新目录。

## 4. 三次真实试次（诚实记录；无脚本重放冒充）

| 目录 | 时间/耗时 | 结果 | 原因与处理 |
|---|---|---|---|
| `independent/run-sandbox-blocked` | 23:56:34 起，177.764 s | Codex rc=0，**0/24**，未产生 submission | 首轮 `-s workspace-write` 下本机 Windows sandbox 被策略禁用（`sandbox log: Windows sandbox selection: disabled`），创建 `out/executor.py`、启动 python、启动中继全部 `blocked by policy`；执行者如实写失败回执。**保留为环境失败证据，不计入 M1 结果**。lead 00:00 指示改用 `-s danger-full-access` 重跑。 |
| `independent/run-relay-bug` | 00:01:43 起，502.722 s | Codex rc=0，**4/24**；1 次被拒 | 中继 bug：`edit_apply` 后把 `edit_applied` 递增到 1，但 `world_query` 等前置判断写成 `if stage["edit_applied"] < 2`（永远不满足），导致两笔 apply 已成功（revision 3）后首次查询被误拒 `STAGE_VIOLATION`。**修复**：4 处改为 `if stage["spawn_applied"] < 1 or stage["edit_applied"] < 1`；改后重跑。失败回执/审计原样保留。 |
| `independent/run` | 00:11:26–00:18:20，413.531 s（中继 83.271 s） | **24/24，0 拒，验收 PASS** | 真实独立试次；执行者自行规划、生成 9,000 Spawn + 100 SetField 参数、逐条执行并自写离线核对，无重试/无伪造；`submission.json` 于 00:17:14 写出（中继 00:16:39 已退出，故 `relay_summary.submission.exists=false` 属正常时序）。 |

**独立性与隔离边界（必须如实引用）**：本轮执行者是独立 Codex CLI 进程（PID 22784，独立会话/线程），只看独立 workspace 内的 `TASK.md`，使用隔离 `CODEX_HOME`（仅临时 `auth.json` + 最小 config，无用户 MCP/插件/会话）；中继与验收器源码不在其 workspace，题面禁止读仓库其它文件与 `.relay`。但**没有 OS 级文件隔离**：首轮 workspace-write 被本机策略拒绝后改用 `danger-full-access`，故隔离等级 = 独立 HOME/workspace + 题面约束 + 中继审计，**不冒充沙箱隔离**。`verification.json.executor.os_level_file_isolation=false`。

## 5. 中继/验收器要点（为什么这样设计）

- **中继**（`xgc/tools/m1/relay.py`，Python 标准库，stdio JSON-RPC 2.0）：自己启动 `xgc mcp stdio`，`initialize` 时预载 `fixtures/seed_1000_v1.json`（经 `world_load`），不把种子/调用序列泄漏给执行者。转发前做严格前置检查：工具白名单（只 7 个业务工具；`world_snapshot`/`world_load`/`world_save`/`world_restore`/`world_stats`/`world_validate`/`world_explain`/`engine_*`/`edit_revert`/`edit_undo`/`edit_plan_prefab_*`/`script_check` 一律 `OUT_OF_TASK_CALL`）、24 总预算与逐工具配额、阶段（两笔 apply 前不许 query/get/digest/sim；`sim_run` 前不许 replay；plan→apply 严格对应）、参数/计划内容校验（9000 Spawn ID 1001..10000 的位置/速度/名称、100 SetField 的偏移、10 页 offset/limit/select 顺序、200 行样本、6 个 get ID、trace_id）。
- **拒绝回执**：JSON-RPC error，`error.data` 含 `error_code`（`OUT_OF_TASK_CALL` / `STAGE_VIOLATION` / `PLAN_MISMATCH` / `QUOTA_EXCEEDED` / `BUDGET_EXHAUSTED` / `INVALID_ARGUMENTS`）、中文 `message` + `guidance`（例如“只允许 24 个业务调用；额外快照/重载不计入 24 次，但会浪费预算”“种子已预载，不要 world_load”）、`forwarded=false`、`counts_toward_24=false`、`remaining_business_calls`、`per_tool_remaining`；拒绝在**转发前**发生，写入 `relay_audit.jsonl`（`tools_call` 行 `decision=rejected`），不计入转发/扣预算；验收器要求 `submission.rejected_calls` 如实披露。首轮/自测中 `world_snapshot`、`world_load` 均被拒且 `remaining=24`。
- **放宽规则（防误伤）**：`world_load` 只允许中继内部预载预登记种子；执行者驱动的 `world_load` 在任何时候都被拒。`edit_apply` 省略 `base_revision`（推荐）或传当前 revision 均可；计划只允许在对应阶段出现；被拒后可修正再发（不占预算）。
- **严格验收器**（`xgc/acceptance/m1/verify.py`）：逐条核对 `relay_audit` 的 24 条 `tools_call(forwarded)` ↔ 24 条 `forwarded_response` ↔ `submission.calls` ↔ xgc 侧 24 个业务 `tools/call`（多余/缺失/重复/乱序/失败均红）；校验每工具配额、offset/limit/select、样本与 10 页行数、50,000 字段格、6 个 get 的实体哈希、digest、终态实体数/next_id/revision/实体 revision 直方图、61 检查点互异哈希、6×61 watch 值（f32 每帧累加容差 `1e-3 + |x|*3e-6`）、回放、被拒披露、`submission.executor` 非 selftest、`TASK.md` 哈希一致；并用本地 oracle 独立复算（独立 `xgc` MCP 会话，不依赖执行者回执）核对终态/查询正文/61 哈希/watch。`verification.json` 的 56 个 check 全部落盘可审计。
- **题面**（`xgc/acceptance/m1/TASK.md`）：只给业务目标/约束/验收点/工具清单与预算/连接方式与回执 schema，**不给调用序列、不给 9000/100 条命令**；要求执行者自行规划一次性搬迁与编辑、如实记录失败，被拒后按 `error.data.guidance` 修正；禁止读 `.relay`、中继/验收器/仓库其它文件。

## 6. 200 行正文与旧数字核对

- 本轮：`world_query` 200 行样本正文 **7,699 B**（UTF-8）+ 整条 JSON-RPC 行 8,653 B；10 页正文分别 37,305 / 41,436×8 / 41,389 B；`50,000` 字段格 = 10,000 行 ×（实体 ID + 4 select 字段）。
- 旧参考：`xgc/CUTOVER.md` 记 compact 后 200 行正文 5,973 B / 整行 6,928 B / 2,770 token（旧 r1 试次，原始回包和模型账本未保留）。
- **未复现 5,973 B**：当前题面样本含 `core.velocity:linear` 列（4 个 select 字段），实体位置 `[id,0.25,-id]`、速度 `[0.5,0,0]`、名称 `Entity {id}`；历史可达的 r2 种子、题面和查询脚本与当前版本等价，但旧 r1 原始回包与模型 token 账本未找齐，无法复算旧值。7,699 B 比 5,973 B 多 1,726 B；已把 `bytes_match_old_5973=false`、`old_cutover_reference_bytes=5973`、`old_cutover_reference_tokens=2770` 写进 `verification.json.body_200_rows`，未把 7,699 当作 5,973。
### 2026-12-21 实际回包计量

保留独立试次第 15 次业务请求的 [200 行正文](fixtures/compact-200.json)，原文没有尾换行。它与中继保存的正文逐字节一致，SHA-256 为 `4b446427f554bc09fcbe36bf5dc99575316f03653dc797542041dcd8d6425eb3`。在安装了 `tiktoken==0.14.0` 的环境中，从仓库根目录复算。

```powershell
python -X utf8 -c "from pathlib import Path; import tiktoken; body=Path('xgc/acceptance/m1/fixtures/compact-200.json').read_bytes(); print(len(body),len(tiktoken.get_encoding('o200k_base').encode_ordinary(body.decode())))"
```

实测 **7,699 B / 3,936 token**。将会话游标替换为 oracle 游标后为 3,939 token。两份正文只在游标上有区别。计数只包括 MCP 的 `content[0].text`，不含 JSON-RPC 包络、提示或工具说明。首次运行需要取得公开的编码表，缓存后可离线复算。

在保有完整中继日志的验收机运行 `python -X utf8 xgc/acceptance/m1/verify.py --mode independent --measure-tokens --output tmp/xgc-goal-1221/m1-counted.json`，原 56 项检查与实际计数检查共 57 项通过。默认不启用编码器，不要求安装 Python 第三方包。计数可用只说明采样完整，本次离线计数仍高于约 3,000 token 的设计目标。

旧试次使用模型会话的完整输入与空白输入之差，旧种子、字段顺序和原始回包均未找齐，不能断言两次差额来自某一列。旧 5,973 B / 2,770 token 仍未复现。

## 7. 访问审计与一次误报说明

- `executor.access_audit`：对 `codex_events.jsonl` 中**非 apply_patch 的 shell 命令**做 pattern 扫描 + workspace 文件范围检查（只允许 `TASK.md`、`out/**`；`.relay/**` 由中继独占，结束时由 `run_trial` 移出）。结果：`pattern_hits=[]`、`unexpected_workspace_files=[]`；12 条命令全部是 `Get-Content` 读 `out/schemas.json`/`out/verify.py`、`python out/executor.py`、离线 `out/verify.py`、列目录等；**未发现访问工作区外文件、读取 `.relay` 审计、读取中继/验收器源码或直连 xgc 的命令**（执行者按题面在 `out/executor.py` 内启动 `relay.py`，路径出现在脚本正文属预期）。
- **曾误报**：首次跑 `verify.py` 时 `independent.agent_access_audit` 红，命中来自工作区内 agent 自写 `out/verify.py`（第一版 pattern 有裸 `verify\.py`）以及 `apply_patch` 补丁正文里复制的 TASK 中继启动命令字符串（`relay.py` 路径，第一版 pattern 匹配 `xgc/tools/m1/(relay|...)\.py`）。逐条核对 agent 的 12 条命令与工作区后确认**没有访问工作区外文件**；已收窄为只审计真实 shell 命令 + 排除 `apply_patch` 正文（写入范围由快照单独核），并把 `prior_false_positive` 写进 `verification.json.executor.access_audit`。
- **局限**：`danger-full-access` 下无 OS 级隔离，无法从密码学上证明执行者从未读取仓库其它文件（若读取未在工具事件/命令中留下痕迹）；本审计只能证明其 shell 命令、写入范围、工作区与 24 次真实调用经中继转发/记账。此局限已写入 `verification.json` 与本 README，不夸大。

## 8. 本地自测 vs 真实独立运行

- **真实独立运行（只有一次成功）**：`independent/run`，由独立 `codex exec` 进程（`gpt-6.3-astra`）读 `TASK.md` 后自行规划、写 `out/executor.py`/`out/business.py`、经中继真实完成 24 调用并写 `submission.json`；`verify.py --mode independent` 验收通过。两次失败试次也是真实 Codex 进程（`run-sandbox-blocked`、`run-relay-bug`），只是未完成 24 调用，保留为环境/中继故障证据。
- **本地自测/复算（不是独立试次）**：`selftest.py` 用脚本化 24 调用验证中继拒绝路径与验收器正/负例；`oracle.py` 用独立 MCP 会话复算期望世界与 61 哈希。它们只证明工具链与判据自洽，**不冒充**独立 Agent 试次。

## 9. 交付文件清单

- `xgc/acceptance/m1/TASK.md`（独立执行题面，含连接方式与回执 schema）
- `xgc/acceptance/m1/spec.py`、`mcp_client.py`、`oracle.py`、`verify.py`、`fixtures/seed_1000_v1.json`、本 `README.md`
- `xgc/tools/m1/relay.py`、`run_trial.py`、`selftest.py`、`make_seed.py`
- 证据：`tmp/xgc-m1-acceptance-r2/`（`verification.json`、`independent/{run,run-sandbox-blocked,run-relay-bug}/`、`oracle/`、`selftest/`、`build-release.log`、`verify_final.log`、`selftest_final.log`）

## 10. 仍缺 / 不代表的事项

1. 旧试次的同口径复现仍缺原始材料，本轮实测见 §6。
2. 无 OS 级文件隔离（`danger-full-access`）；访问审计为尽力而为的日志+工作区核对。
3. 仅一次成功的独立试次（按指示失败后最多重试一次，未继续刷试次）；两次失败分别归因于本机 Windows sandbox 策略与中继阶段判断 bug，均已留证并修复。
4. `run_trial.py` 会重建 `--run-dir`；重跑前备份本轮 `independent/run`，否则会覆盖本回执。
