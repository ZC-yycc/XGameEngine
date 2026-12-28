# M6 独立真实项目与发布 / 回滚演练（LanternHarbor）

> 本目录是 M6「独立真实项目、完整迁移、冻结、正式发布与回滚」的验收证据、复跑脚本与缺口记录。
> 独立项目本身见 [`../real-project/README.md`](../real-project/README.md)。
> 对应共享任务：`task-5`（M6 主任务）与 `task-10`（M6 G1 音频闭包修复）；对应设计 [`§15.5 割接门禁`](../../../Docs/引擎框架设计.md) 与 [`§15.6 回滚`](../../../Docs/引擎框架设计.md)，以及 [`CUTOVER.md`](../../CUTOVER.md) 494–508（三个独立迁移样例，末尾声明「独立真实项目、完整迁移和冻结、发布及回滚演练仍待验收」）与 653–708（三关回放 / 打包依赖 / 回滚机制）。
> **2026-12-18 02:28–02:48（task-10）更新**：G1「`xgc pack` 不收录仅被脚本字符串引用的 WAV」已在 `xgc/crates/xgc-asset/src/cook.rs` 修复并完成红→绿与整包回放复验；本文件 §0/§1/§3/§5/§6/§7/§8/§9 已同步为修复后的数字。修复前证据保留在 `evidence/task10-g1/red-old/`、`evidence/cooked/`、`evidence/drill-pre-g1/`。
> **2026-12-18 G4 补测**：`steady_state`/`hash_allocation` 零分配回归与三示例 CPU 重跑记录在 `tmp/xgc-m6-g4/REPORT.md`，m2-course headless golden 已重录，详见 [`CUTOVER.md`](../../CUTOVER.md) §10.4–§10.5。
> **2026-12-21 复验**：G3 严格同取景对照两帧均通过（内部 0.0009% / 0.0002%），并修复切关后的阴影实例缓冲越界，895 步轨迹逐字节不变；证据和复跑方法见 [G3](evidence/g3-strict-parity/README.md)。G4 固定仿真 Debug / Release 完成 trace 懒预留及 Rapier 残量归因（434 次 / 37,744 B，自有层在该夹具下为 0），完整整帧零分配仍开放，见 [G4](evidence/g4-allocation/README.md)。本文件 §0/§1 为当前结论，§2–§9 保留 2026-12-18 原始回执与旧取景口径结果。
> **2026-12-22 Release 复测**：`xgc-sim` 的 `steady_state` 目标 8 项中 8 项通过，基础世界、刚体睡眠稳态和 UI 60 帧均为 0 次 / 0 B，运动学父链用例保持 180 次 / 5,760 B 的已知正向分配。`hash_allocation` 3 项全部通过，动画层、状态和 LOD 路径均为 0 次分配。完整整帧与持续运动的零分配门槛仍按 CUTOVER 保持开放。日志见 [`evidence/g4-allocation/steady-state-release-20261222-rerun.log`](evidence/g4-allocation/steady-state-release-20261222-rerun.log)（SHA-256 `0E93BF4B98E3904F18768D173B8819E2E17EAB57E362E907F83A5A1C7B466B36`）和 [`evidence/g4-allocation/hash-allocation-release-20261222-rerun.log`](evidence/g4-allocation/hash-allocation-release-20261222-rerun.log)（SHA-256 `EED0EAB39FB19032F0DB4FD9F43DF969F326127CBE9909DE141CF8E1910FAF06`）。
> **2026-12-22 Release 当前工作区复跑**：同一 `steady_state` 目标以 `--include-ignored` 再执行，9 项全部通过，600 帧吞吐为 13.7026 ms（0.023 ms/帧）。基础世界、刚体睡眠稳态和 UI 60 帧仍为 0 次 / 0 B，运动学父链保持 180 次 / 5,760 B。该复跑只补充本机收据，完整整帧和持续运动的 Rapier 残量仍使 G4 与 XG-Bench 门槛开放。日志为 [`evidence/g4-allocation/steady-state-release-current-20261222.log`](evidence/g4-allocation/steady-state-release-current-20261222.log)，SHA-256 `9936BA51E7EAA2951190579B572540ABB771C270DDB8C4E81A8FD3ECFC202263`。
> **2026-12-22 编辑器无头入口**：`xgc-editor --headless xgc/acceptance/real-project/LanternHarbor-xgc` 以 Release 之外的本地 debug 构建复验退出 0，读出 `entities=21`、状态哈希 `f40ed748b8d66dd4`、项目 `LanternHarbor` 和入口场景 `harbor`。该入口复用 `EditorState::open`，只读、不创建原生窗口、不写项目文件。回执见 [`evidence/g2-editor-headless-20261222.log`](evidence/g2-editor-headless-20261222.log)，SHA-256 `CB91EFB9587469C27B7ABEAC6AD88B99CD12283855F85B92ED957C540415A951`。`--ui-shot <PNG> --ui-size WxH` 也已补上，三档含真实生产 Renderer 视口的只读截图见 [`evidence/g2-editor-ui-shot/README.md`](evidence/g2-editor-ui-shot/README.md)。无头入口没有覆盖原生窗口交换链、真实鼠标操控和 present 时刻。

## 0. 结论摘要

- **独立真实项目 `LanternHarbor`**（灯港夜航）是为 M6 从零创作的 2 场景、43 实体的完整小游戏：旧 XGameEngine 格式源 → `migrate --dry-run` → `migrate` → `xgc check` **全退出 0**；不是从 XGame / 三个样例 / m2-course 复制（项目构成、玩法与生成器见 [`../real-project/README.md`](../real-project/README.md)）。
- **可玩与可观察结果**：895 步输入（WASD + E）完成两场景，第 545 步启航切入灯塔，终态 19 实体 / 2 脚本 / 哈希 `ae1dbd92756eec12`；HUD 文案、Lua 路标、PCM 采样、世界轨迹均可核对。2026-12-18 游戏相机回放对照旧端截图过 `xgc gate`（总差异 0.28% / 0.41%，结构 0.0813% / 0.0353%），严格内部线超限（0.0190% / 0.0128%）。2026-12-21 共用旧端同口径截图路径后总差异为 0.1962% / 0.2875%，结构 0.0237% / 0.0056%，内部 0.0009% / 0.0002%，两帧**严格通过**；历史阈值保持不变。见 [G3 复验](evidence/g3-strict-parity/README.md)及 §4 原始对照。
- **G1 音频闭包已修复（task-10）**：`cook`/`pack` 依赖闭包现在扫描运行时脚本字符串里的项目相对资产路径。`LanternHarbor` 的 `pack` 从 35 个内容文件（无 Audio）变为 **39 个**（包清单 40 文件，含 `bell.wav`/`tide.wav` 及 `.meta`）；**整包 CPU 回放与原生 CPU 回放 trace 逐字节全等**（895 行、SHA-256 `7e0f9409…`，含 PCM 列；非零区间 `[35,82] [153,200] [278,325] [615,658] [735,778] [875,895]`，`sum(pcm_nonzero)=201703`），cooked 日志 **0 条 `audio:` 失败**，世界哈希 `ae1dbd92756eec12` 与 PNG/HUD 不变。旧实现先红（`red-old/`：35 文件 / PCM 全零 / 2 条 audio 失败；3 个新测试失败）后绿（10/10 通过）；受影响 crate 聚焦 clippy（`-D warnings`）exit 0、`check-no-compat -Enforce` 无新增。
- **冻结 / 发布 / 回滚 / 篡改拒绝演练全部通过**：13 步、16 条断言全过（`evidence/drill/drill-summary.json`，2026-12-18 02:47:41–02:47:47）：冻结 v1 包 `7fbb0473…`（40 文件，含 2 WAV）→ 发布 v2 `81c63dac…`（回放 `8e7aad9759e1b36a`）→ 回滚冻结包（回到 `7fbb0473…` / `ae1dbd92…`）→ 模拟中断后坏源打包失败并自动恢复上一版 → 篡改包内脚本/世界被播放器退出 1 拒绝 → 删模型后 `check` 退出 2。无原生插件，插件 SHA-256 授权**不适用**。
- **已记录缺口（不伪造通过）**：
  - **G2 编辑器**：已补通用只读 `--headless` 打开检查与使用生产 Renderer 的 `--ui-shot` 视口截图，三档复验见 `evidence/g2-editor-ui-shot/README.md`。原生窗口交换链、真实鼠标操控与 present 仍开放。此前实窗打开 + 渲染证据保留在 `evidence/g2-editor-window/`，边界见 §3 A19。
  - **G4 完整整帧零分配 / XG-Bench** 仍开放：Debug、Release 固定仿真已验证自有层 0、Rapier 残量 434 次 / 37,744 B；综合性能门槛见 CUTOVER，[分配复测](evidence/g4-allocation/README.md)。
  - **G1 整包 GPU 回放已复核**。2026-12-26 从 `acceptance/real-project/LanternHarbor-xgc` 重打 XGCB v9 包，按下文 A9、A10 的输入与截图帧各跑一次。原生项目和发布包的 895 步轨迹（含 PCM）、三张 PNG、三份 HUD 和 GPU 指纹逐字节一致，复现[原生轨迹](evidence/xgc-gpu/voyage-895-r1/trace.txt)。见[文件摘要](../s1/evidence/xgcb-20261226/harbor.json)、[原生输出](../s1/evidence/xgcb-20261226/harbor-native-replay.log)与[发布包输出](../s1/evidence/xgcb-20261226/harbor-pack-replay.log)。跨机回滚仍未验收。

- **复跑**：`bash xgc/acceptance/m6-real/repro.sh`（纯 CPU；task-10 后已实测 `TS=task10-g1b`，退出 0，含整包回放与 WAV 闭包断言）；此前基线为 `repro-20261218-001329`；`--with-gpu` 追加旧/新截图对照，见 §9。
- **task-10 复跑（2026-12-18 02:47）**：`TS=task10-g1b bash xgc/acceptance/m6-real/repro.sh` 全步 exit 0（`tmp/xgc-m6-real/repro-task10-g1b/exit-codes.txt`：9 条命令 `exit=0` + 3 条断言 `OK`，SHA-256 `b767dc6b…`）；`lua-api: legacy=182 registered=182 missing=0 standard_only=0 extra=0`（M4 收口后）；`check: scenes=2 entities=43 prefabs=1 scripts=3 assets=18 problems=0`；`pack: 39 个文件（含 2 个 XGCB 世界）`；native 与 cooked 全 trace（含 PCM）逐字节相同；drill 13 步 / 16 断言全过。红/绿与 xgc-asset 测试见 §3 A21。首次取证（23:48/00:13）使用 21:30 构建（M4 前，`real-project/migration/` 原始回执为 `legacy=182 registered=180 missing=2`），该旧回执按原样保留。

### 本机搬迁隔离复验

2026-12-22 以验收机现有构建生成 39 文件 cooked 包，将整包复制到更深的独立目录后分别执行 895 步回放。原包和搬迁包的文件表摘要均为 `d2fbc31c603c060c6a8baba6a70410e47faf3c7967484e17c1c7f19db8b1b6a7`，trace 均为 `7e0f94097acbe9750bc9560c54e09c72da5e34d7ef1f842f14ad4d7cdd933b39`，终态均为 `ae1dbd92756eec12`，原包文件表在回放后保持不变。复跑脚本和机读回执见 [`evidence/portable-relocation/README.md`](evidence/portable-relocation/README.md)。

这项复验只证明包内相对路径和搬迁后的本机回放隔离。它不包含第二台机器，因此不能关闭跨机隔离回滚门槛。

### 发布者签名与本机搬迁

2026-12-28 使用 `acceptance/real-project/LanternHarbor-xgc` 的副本，体检 2 场景、43 实体、0 问题。打包 39 个文件后使用一次性密钥签发，删除私钥，再执行验签和 60 步 `run-cooked`。用 OpenSSL 3.2.1 按[签名消息格式](../../docs/reference.md#包清单摘要)独立复验通过。仅更换公钥时，`verify-package` 和播放器均退出 1，未创建回放目录。

在 `xgc/` 下按[签发示例](../../docs/user-guide.md#95-发布者签名)准备包与签名，使用独立核对的公钥和全新输出目录复跑。

```powershell
python -B -X utf8 acceptance/m6-real/portable_relocation.py `
  --player (Get-Command xgc-player).Source --package .\release\package `
  --input acceptance/real-project/inputs/voyage-895.input --frames 895 `
  --publisher $public .\release\harbor.sig --out ..\tmp\m6-signed-replay
```

[本机回执](evidence/portable-relocation/signed-20261228.json)中的公钥只用于该次测试。原包与深层目录副本分别用同一公钥和各自的包外签名文件启动。两份文件表一致，回放后均无变化。两次 895 步回放的 896 行轨迹均与[冻结版回滚轨迹](evidence/drill/replays/v1-rollback/trace.txt)逐字节相同，终态 `ae1dbd92756eec12`。此项只验本机构建功能，跨机隔离回滚仍待第二台物理机复验。

### 跨构建机增量复验

2026-12-28 在本机两个独立目录运行 [LanternHarbor 传输演练](delta_transfer.py)。发送端只保留基包清单供增量命令读取，沿用冻结演练的灯塔脚本变更。接收端自行构建基包后移除项目副本，用目标发布者签名验证增量。以下数字来自[本机回执](evidence/delta-20261228.json)和本机传输目录。

| 核对项 | 结果 |
|---|---|
| 目标文件表 | 39 项中 38 项复用，只有 `Scripts/lighthouse.lua` 需要传输正文 |
| 传输文件 | 正文 3,795 字节，增量清单 8,392 字节，签名 64 字节。另有验收专用回执，未计入发布物 |
| 重建结果 | 含 `cook.json` 共 40 个文件、261,784 字节，文件集合、长度及逐文件 SHA-256 与独立全量构建一致。原基包未变 |
| 运行 | 两端验签通过，60 帧运行均为 21 实体、2 脚本、终态 `4949c91b38d66dd4` |
| 本机追加回放 | 用提交 `8a4b4fa` 的播放器验签并回放还原包 895 步。896 行轨迹与[第二版发布记录](evidence/drill/replays/v2-released/trace.txt)逐字节相同，终态 `8e7aad9759e1b36a` |

在 `xgc/` 下用新工作目录复跑，省略 `--cli` 时自动用 Cargo 编译当前 CLI。两机分别执行一条命令，中间只搬运 `transfer` 目录。传输回执携带一次性测试公钥，正式发布时按[签发流程](../../docs/user-guide.md#95-发布者签名)独立固定公钥。

```powershell
python -B -X utf8 acceptance/m6-real/delta_transfer.py produce --work ..\tmp\producer --transfer ..\tmp\transfer
python -B -X utf8 acceptance/m6-real/delta_transfer.py consume --work ..\tmp\consumer --transfer ..\tmp\transfer
```

[Windows CI](../../../.github/workflows/xgc.yml) 的 `check` 和 `delta` 在不同的托管运行器上各自检出并编译。对照时检查同一提交、同一运行编号、不同任务名，保留 `xgc-delta-<运行编号>` 和 `xgc-delta-result-<运行编号>`。这项验收只覆盖构建机之间的增量传输和重建。隔离发布与回滚仍需第二台物理验收机。

### 新旧引擎隔离回滚

主线只构建 XGC。当前 [工作流](../../../.github/workflows/xgc.yml) 将冻结标签对应的 `1734c51` 单独检出到 `frozen-engine`，并把该目录传给 `delivery.py frozen --frozen-root`。[本地复验](../../../Docs/决策记录.md#产品切换)也使用独立检出。下文提交号对应当时的演练。

2026-12-28 使用提交 `801b118` 中的两套引擎和同一份 LanternHarbor 旧项目做本机演练。旧端执行体检和构建，核对包内 `LanternHarbor.exe` 与构建出的播放器逐字节一致，再由同版编辑器的 `--headless` 入口驱动包内项目。XGC 重新干跑、迁移、体检、打包、签发并验签。私钥留在构建端，签发后即删除。接收目录只放两套交付物、输入和验收脚本。

| 阶段 | [本机回执](evidence/isolation-20261228.json)及故障复验 |
|---|---|
| 旧端启动和回滚后重启 | 各跑 895 步，注入 26 个事件，切关一次。灯塔点亮，终态 19 实体，场景文件均为 27,120 字节，SHA-256 均为 `d788ac12…` |
| XGC 接管 | 播放器验签后跑完 895 步，终态 `ae1dbd92756eec12`，世界与 PCM 完整轨迹和[冻结轨迹](evidence/drill/replays/v1/trace.txt)一致 |
| 另一次演练只换错发布者公钥并重算交付清单摘要 | 播放器退出 1，未创建回放目录。旧包自动恢复并再次通关，场景文件不变，未生成成功回执 |

[Windows CI](../../../.github/workflows/xgc.yml) 的 `frozen` 取固定提交的旧引擎，`check` 取本次提交的 XGC。两个任务用[同一构建脚本](delivery.py)封装产物并独立传递各自的清单摘要。第三个任务 `rollback` 不检出仓库，核对本次提交与运行编号，执行[隔离回放](isolation.py)和[切换脚本中断演练](switch_drill.py)，保存 `xgc-m6-rollback-<运行编号>`。本项覆盖无头回放，不涉及原生插件、显卡呈现或生产发布。固定提交只用作演练基线，未创建正式冻结标签。

**物理机复跑**。在另一台 Windows x64 上准备 Python 3.10 或更高版本。将同次运行的 `xgc-m6-frozen-<运行编号>` 和 `xgc-m6-current-<运行编号>` 分别解压到新目录下的 `kit\frozen` 和 `kit\xgc`。从两个构建任务的日志单独取得 `sha256=` 后的值，分别赋给 `$oldHash` 和 `$xgcHash`。在含 `kit` 的目录执行下列命令，无需安装 Rust。

```powershell
$manifest = '.\kit\xgc\delivery.json'
$script = '.\kit\xgc\isolation.py'
if ((Get-FileHash -LiteralPath $manifest).Hash -ne $xgcHash) { throw '交付清单不符' }
$files = (Get-Content -Raw -LiteralPath $manifest | ConvertFrom-Json).files
if ((Get-FileHash -LiteralPath $script).Hash -ne $files.'isolation.py') { throw '入口脚本不符' }
python -I -B -X utf8 $script --kit .\kit --out .\trial --frozen-sha256 $oldHash --xgc-sha256 $xgcHash
```

只在新建的 `trial` 里切换副本。保留该目录及验收机身份记录，成功时可对照 `result.json`、`before`、`published`、`published/recovery` 和 `after`。托管任务编号不能证明物理机独立，脚本保留 `cross_machine_gate_closed=false`，由[割接记录](../../CUTOVER.md#仍开放的割接条件)单独核对。

**验收同时要求进程退出 0 和完整回执。** 2026-12-28 本机复跑 `89f7e29` 离线包时，首次在结束前核验 `kit/xgc` 报差异，没有成功回执。事后 ZIP 校验、交付目录与现场副本共 182 个文件的无缓冲及普通复读均匹配，最初出现差异的文件无法确定。独立目录的另一次运行已写出一致的回执与轨迹，但 Python 进程以 `0xC0000005` 退出。两次均按失败保留，不能用后续复读覆盖，也不能仅凭[本机内存诊断](../s5/README.md#2026-12-28-验收机与程序校验)断定故障原因。

交付校验只解析刚刚核对过摘要的清单原文。遇到内容差异时，保留标准错误中的包路径、相对文件名、预期摘要和本次实读摘要。不要原地重跑覆盖失败现场。

### 发布进程中断与离线恢复

2026-12-28 分两层复验 [`recover-package`](../../docs/user-guide.md#97-发布中断后离线恢复)。两条命令在 `xgc/` 下运行。

```powershell
cargo test --locked -p xgc-asset --lib cook::publish::crash::recover_after_process_kill -- --exact
cargo test --locked -p xgc-cli --test publisher recover_
```

1. [进程测试](../../crates/xgc-asset/src/cook/publish/crash.rs)用资产包原地应用真实增量。父进程确认发布锁被占用后，分别在打标、旧包移走、新包就位、旧包移入清理目录时强制终止子进程。每次都确认锁释放，移除源项目和增量目录，再恢复两次。前两次中断保留旧版，后两次保留新版。文件字节、完整清单、事务标记和私有暂存目录归属均已核对。中断点只编译进单元测试。
2. [接收端演练](isolation.py)使用交付清单中的 `xgc.exe`。在独立目录复现正式路径为空、旧包仍在 previous 的现场，用包外签名恢复两次，再从恢复目录启动灯港项目。首次接管和恢复后均为 895 步、19 实体，896 行世界与 PCM 轨迹和[冻结记录](evidence/drill/replays/v1/trace.txt)逐字节一致。回执中的 `published.recovered` 记录第二次回放。另用错误公钥复验，命令退出 1，原包及标记未动。[拒绝路径测试](../../crates/xgc-cli/tests/publisher.rs)还覆盖新旧签名错用、包类型冲突和任一侧正文损坏。

### 切换脚本中断后恢复旧包

如果 `isolation.py` 在新旧引擎切换期间被强制终止，保留本机原有的 `trial` 目录、交付包和两份独立摘要。按[物理机复跑步骤](#新旧引擎隔离回滚)重新核对入口脚本和清单，再执行下列命令。仅限本次演练原目录，复制到其他位置会改变目录身份。

```powershell
python -I -B -X utf8 $script --recover --kit .\kit --out .\trial --frozen-sha256 $oldHash --xgc-sha256 $xgcHash
```

首次改名前写入 `trial/switch.json`，锁一直持有到回放和记录结束。恢复与正常回滚共用同一段代码。先核对原目录身份、两份摘要和切换前的场景，再从 `held` 或 `live` 验证冻结实物。运行过的候选包即使被写坏也留在 `retired`，尚未接管时留在 `next`。切换仍在进行、身份冲突、旧包损坏或已有完整回执时拒绝接管。

成功后从 `live` 回放旧端，新建 `trial/recovery-<编号>/result.json`，其中 `recovered_only=true`。重试会保留前次记录。要取得完整演练回执，须在全新目录重跑正常切换。这里验证进程中断，不保证整机断电后的持久性，也不改变物理机验收状态。

**复现四处进程中断**。在已核对两份摘要的交付目录中运行下列命令，`cuts` 必须是新目录。[故障演练](switch_drill.py)只终止自己启动的隔离切换子进程。

```powershell
$drill = '.\kit\xgc\switch_drill.py'
if ((Get-FileHash -LiteralPath $drill).Hash -ne $files.'switch_drill.py') { throw '演练入口不符' }
python -I -B -X utf8 $drill --kit .\kit --out .\cuts --frozen-sha256 $oldHash --xgc-sha256 $xgcHash
```

2026-12-28 本机用真实交付物分别在 `live → held`、`next → live`、`live → retired`、`held → live` 完成后验证并发恢复被拒，终止进程，再独立恢复两次。八次旧端均跑完 895 步、26 个输入事件，灯塔终态 19 实体，场景与切换前逐字节一致，SHA-256 均为 `d788ac12ed22ee35a94139bef52c259e4f0236f0e39bed07812137bb494a0355`。核对 `cuts/summary.json`、各中断目录的 `before` 和两份 `recovery-*`。CI 把同一组证据保存在回滚产物的 `cuts/` 下。

## 1. §15.5 逐项验收（本任务视角）

| # | §15.5 要求 | 本任务结论 | 证据 / 说明 |
|---|---|---|---|
| 1 | P0 能力全 ✅、P1 差距有明确排期 | **不适用 / 依赖全局** | 能力状态与排期由 `xgc/STATUS.md`、`Docs/差距分析.md` 与 CUTOVER 门槛矩阵负责；本任务未重新评估 P0/P1。 |
| 2 | 3 个示例项目 + 1 个真实项目迁移后 `check` 0 问题、可玩、golden 通过 | **真实项目通过已测门槛**：`check` 0 问题 ✅、可玩 ✅、`gate` ✅、严格同取景 ✅、G1 后整包与原生 CPU 回放一致 ✅；三示例的组合验收见全局记录 | 迁移与 `check`：§3 A2–A5；可玩：§3 A9/A14/A15；原始游戏相机对照：§4；严格同取景：[G3](evidence/g3-strict-parity/README.md)；三个示例见 [m6-samples](../m6-samples/README.md) 与 CUTOVER。 |
| 3 | XG-Bench 中档预算全绿，且不劣于旧引擎同场景 | **仍开放** | S1/S2/S4 等预算、S5 流式复验与其余负载的当前状态统一见 CUTOVER；本文件的截图与分配用例只证明相应功能和分配次数。 |
| 4 | 确定性 / 截图 / 零分配 / 回放四条门禁全绿 | **部分通过，完整零分配仍开放** | 确定性 ✅（同机重复、多次迁移产物与 pack 摘要逐字节一致）；截图：`gate` ✅ / 严格同取景 ✅（[G3](evidence/g3-strict-parity/README.md)，旧游戏相机超限结果见 §4）；回放 ✅（原生和整包的 CPU、GPU 四路 895 步 trace 均为 `7e0f9409…`，见 §5）；[G4 仿真 Debug/Release](evidence/g4-allocation/README.md)各 11 通过 / 1 忽略，该夹具中自有层 0，仍有 434 次 / 37,744 B Rapier 残量且未覆盖全帧；示例三关 37,255 步 golden 见 CUTOVER。 |
| 5 | 发布 / 回滚 / 迁移三条演练成功 | **通过** | 迁移：§3 A2–A5（`unmatched=0`，43 实体 1:1 映射）；发布：§6 冻结 v1（40 文件 `7fbb0473…`）→ v2 替换（`81c63dac…` / `8e7aad97…`）；回滚：§6 回滚冻结包→回放回 `7fbb0473…` / `ae1dbd92…`；另加中断恢复与 3 项篡改拒绝。插件授权 N/A（无原生插件，既有插件证据见 `examples/behaviors-plugin/README.md` 与 CUTOVER 693–699）。 |
| 6 | 文档（用户指南 / 参考 / 迁移指南）齐备 | **不适用 / 依赖文档任务** | 本任务交付两份中文 README（`real-project/README.md`、本文件）、G1 修复证据（`evidence/task10-g1/`）与 CUTOVER 建议文本（§8）；用户指南 / 参考 / 迁移指南的齐备性由文档任务与 lead 判定，不构成本任务单独结论。 |

**总体**：§15.5 第 2、5 条在独立真实项目维度的已测入口取得可复现闭环，G1 音频闭包与 CPU 回放一致性、G3 严格同取景截图均通过；第 4 条的完整整帧零分配与第 1/3/6 条的全局结论见 CUTOVER，§15.5 尚未整体通过。

## 2. 环境、构建与时间窗

- 主机：Windows 10 / i7-10700 / 32 GB / RTX 2060，驱动 610.88，Vulkan；XGC 侧报告 `evidence/xgc-gpu/voyage-895-r1/gpu.txt`、旧端报告 `evidence/legacy-gpu/*.json` 的 `screenshot.adapter`。
- 二进制（全部 debug，非 release）：
  - `xgc/target/debug/xgc.exe`：**2026-12-18 02:45:45 重建（含 task-10 G1 修复）**，39,194,112 B；`evidence/task10-g1/build-xgc.log`。
  - `xgc/target/debug/xgc-player.exe`：2026-12-18 02:06 构建；**task-10 未重建**（`cargo build -p xgc-player` 因另一 agent 的 37255 步 probe 占用 `xgc-player.exe` 报 `拒绝访问`；本任务未改 player 与读包路径，现有 player 读新包正常；`evidence/task10-g1/build-player.log`）。
  - `xgc/target/debug/xgc-editor.exe`：01:55 构建（G2 实窗用；不含 task-10 G1 修复，与 G2 结论无关）。
  - 旧端 `tmp/xgc-m6-samples-next/actual-7da5eba/legacy-build/target/debug/xgame-editor.exe`（旧仓库 `7da5eba` 构建，`build.exit.txt=0`；来源见 `tmp/xgc-m6-samples-next/README.md`）。
  - 03:xx 前另有一次 `xgc.exe` 重建（01:08，M4 收口后）用于 01:09 复跑；23:48–00:13 的 GPU 截图与首轮迁移使用 21:30 构建。
- **GPU 协调与时间**（lead 批准 23:45–00:05 独占窗口）：
  - 批次 1（`evidence/gpu-timeline.txt`）：23:51:55–23:51:59 旧端 4 次截图（harbor×2、lighthouse×2），23:52:28–23:52:33 XGC 整包/原生回放 2 次；串行，间隔处无其它 GPU 进程。
  - 批次 2（`evidence/edge/gpu-batch.log`）：23:59:52 批前只看到 `cargo`/`rustc`（m2-s1 的 CPU 阶段），无其它 GPU 进程；00:00:57–00:01:01 旧端 harbor-300/301 与 XGC harbor-300/301 串行；00:01:14–00:01:17 两次整包回放；均串行，单进程耗时 0–2 s。
  - 00:01:17 之后未再使用 GPU；00:09 的冻结/回滚演练、00:13 与 01:09 的 `repro.sh`、task-10 的红/绿测试、构建（02:29–02:46）与复跑（02:47）均为 CPU；可能与 m2-s1/m3 的 CPU 阶段并发，但不占 GPU。**未运行** `m2-s1` / `m5-cpu` 的 release 基准，未做高频 `nvidia-smi` 采样。
  - 说明：本任务只记录「本机 GPU 批次内没有其它 GPU 进程」，不声称对 m5 基准无影响；m5 基线已在 23:38:35 完成（lead 通知）。
- 写入范围：只写 `xgc/acceptance/real-project/**`、`xgc/acceptance/m6-real/**`、`tmp/xgc-m6-real/**`（task-10 另含 `xgc/crates/xgc-asset/src/cook.rs` 与 `xgc/crates/xgc-cli/tests/cooked_publish.rs`）；未改旧仓库、`CUTOVER.md`、其它文档；未 `git commit/push`。旧端 `--check`/`--headless` 会在 `C:\Users\Administrator\AppData\Roaming\XGameEngine\logs\Editor.log` 写日志（仓库外，旧引擎行为）。

## 3. 验收矩阵（命令 → 实际结果 → 退出码 → 证据）

以下命令均在仓库根执行；`XGC=xgc/target/debug/xgc.exe`、`PLAYER=xgc/target/debug/xgc-player.exe`、`LEGACY=tmp/xgc-m6-samples-next/actual-7da5eba/legacy-build/target/debug/xgame-editor.exe`。`T=tmp/xgc-m6-real/20261217-2348`（23:48–00:13 首轮，G1 修复前），`T10=tmp/xgc-m6-real/repro-task10-g1b`（02:47 task-10 复跑，G1 修复后），`EV=xgc/acceptance/m6-real/evidence`。

| 编号 | 步骤 | 命令（关键参数） | 实际结果（摘要） | 退出码 | 证据 |
|---|---|---|---|---|---|
| A1 | 生成旧格式源 | `python xgc/acceptance/real-project/generate.py` | 重建 `LanternHarbor/`（40 文件）与 `inputs/`；确定性 GUID/几何/音频 | 0 | `real-project/LanternHarbor/`、`inputs/` |
| A2 | 旧端检查 | `$LEGACY --check xgc/acceptance/real-project/LanternHarbor` | `check: scenes=2 entities=43 lights=2 script_refs=4 audio_refs=0 material_refs=33 assets=18` / `OK (all referenced assets exist)` / `build scenes=2 order=[Scenes/harbor.ron, Scenes/lighthouse.ron]` | 0 | `real-project/migration/legacy-check.log`、`T/legacy-check.log`、`T10/logs/legacy-check.log` |
| A3 | 迁移 dry-run | `$XGC migrate --dry-run xgc/acceptance/real-project/LanternHarbor <新目录>` | `migrate: project=LanternHarbor scenes=2 entities=43 copied=36 prefabs=1 prefab_entities=2 components=261 asset_references=52 entity_references=19 unmatched=0`；原始回执（21:30 构建，M4 前）`lua-api: legacy=182 registered=180 missing=2 standard_only=2 extra=0`（`error`,`warn`）；最终树重建（02:47）为 `legacy=182 registered=182 missing=0 standard_only=0 extra=0`；无写入 | 0 | `real-project/migration/migrate-dryrun.log`、`T10/logs/migrate-dry-run.log`（`dry-run wrote nothing: OK`） |
| A4 | 正式迁移 | `$XGC migrate xgc/acceptance/real-project/LanternHarbor $T10/migrated/LanternHarbor` | 输出到新目录，旧源不动；2 场景、43 实体同号映射；产物 41 文件（+空路径锁 `.xgc-project.lock`）；与 23:48 / 00:13 / 01:09 迁移产物逐文件 SHA 相同（41 文件树摘要 `5ae02e41…`） | 0 | `T10/logs/migrate.log`、`real-project/migration/migrate.log`、`real-project/LanternHarbor-xgc/`、`entity-id-map.json` |
| A5 | XGC 检查 | `$XGC check $T10/migrated/LanternHarbor` | `check: project=LanternHarbor scenes=2 entities=43 prefabs=1 scripts=3 assets=18 problems=0` / `check: OK` | 0 | `T10/logs/check.log`、`real-project/migration/check.log` |
| A6 | 旧端 harbor 第 300 帧（GPU，G1 修复前） | `$LEGACY --headless --frames 300 --shot-size 1280x720 --screenshot $EV/legacy-gpu/harbor-300-r1.png --report $EV/legacy-gpu/harbor-300-r1.json --input-script xgc/acceptance/real-project/inputs/harbor-300.json xgc/acceptance/real-project/LanternHarbor`（共 2 次） | `ok=true frames=300`；相机 `mode=scene eye=[0,6.5,-10.5] target=[0.01643,6.02352,-9.62097]`；两次 PNG 逐字节一致 | 0 / 0 | `EV/legacy-gpu/harbor-300-r{1,2}.{png,json}`、`T/gpu-timeline.txt` |
| A7 | 旧端 lighthouse 第 350 帧（GPU，G1 修复前） | 同上，用临时副本 `T/legacy-lighthouse-entry`（仅把 `entry_scene` 改为 `Scenes/lighthouse.ron`，旧端无 `--scene`），`--frames 350 --input-script inputs/lighthouse-350.json`，2 次 | `ok=true frames=350`；相机 `eye=[8,6,-12]`；两次 PNG 逐字节一致 | 0 / 0 | `EV/legacy-gpu/lighthouse-350-r{1,2}.{png,json}` |
| A8 | 旧端 harbor 第 301 帧（GPU，边界对齐，G1 修复前） | 同 A6，`--frames 301 --input-script inputs/harbor-301.json` | `ok=true frames=301 input_events=8`；旧端 300 帧报告 `input_events=7`（第 301 帧的 `D up` 被丢） | 0 | `EV/edge/legacy-gpu/harbor-300.{png,json,log}`、`harbor-301.{png,json,log}` |
| A9 | XGC 整包 GPU 回放（2 次，**G1 修复前**） | `$PLAYER $T/deliverable/package 895 --replay xgc/acceptance/real-project/inputs/voyage-895.input $T/cooked/voyage-895-r1 --capture 300,560,895`（r2 换输出目录） | 退出 0；`frames=895 entities=19 scripts=2 hash=ae1dbd92756eec12`；`frame-{300,560,895}.png/.hud.txt`、`gpu.txt`；r1=r2 逐字节一致；当时包 36 文件无 Audio，trace PCM 全 0、2 条 audio 失败（`f7228764…`）。**G1 修复后未重跑 GPU**；图像/HUD 不受音频闭包影响（世界哈希、HUD 与原生一致），音频已在 CPU 路复验 | 0 / 0 | `EV/cooked/voyage-895-r{1,2}/`、`T/edge/cooked/*.log`、`EV/edge/gpu-batch.log` |
| A10 | XGC 原生 GPU 回放（2 次，G1 修复前） | `$PLAYER $T/migrated/LanternHarbor 895 --replay inputs/voyage-895.input $T/xgc-gpu/voyage-895-r1 --capture 300,560,895`（r2 换目录） | 退出 0；`hash=ae1dbd92756eec12`；PNG/HUD/trace 与 r1 逐字节一致，且 PNG/HUD 与 cooked 逐字节一致（`sha256sum` 对拍）；trace `7e0f9409…` 与 task-10 后原生/整包 CPU trace 相同 | 0 / 0 | `EV/xgc-gpu/voyage-895-r{1,2}/`、`T/gpu-timeline.txt` |
| A11 | 单场景边界回放（GPU，G1 修复前） | `$PLAYER $T/migrated/LanternHarbor 300 --replay inputs/harbor-300.input $EV/edge/xgc-gpu/harbor-300 --capture 300`；301 同理 | 300：`entities=18 hash=cdabbe52e2883404`；301：`hash=83ebe49ea2883404`（松键帧）；trace 第 300 行与 895 步回放第 300 行逐字节一致 | 0 / 0 | `EV/edge/xgc-gpu/harbor-{300,301}/`、`T/xgc-cpu-edge/` |
| A12 | 旧/新 300 帧对照 | `$XGC image-diff EV/legacy-gpu/harbor-300-r1.png EV/xgc-gpu/voyage-895-r1/frame-300.png`；`$XGC parity <旧> <新>`；301 同理 | 300：差异 2610/921600（0.28%）`mean_abs=0.02 max=143`；结构 749（0.0813%）过 gate（≤0.5% / ≤2%）；严格 parity 内部 175（0.0190%）→ 未通过（exit 1，诊断）。301：差异 2605（0.28%）`max=143`，结构 755（0.082%），内部 178（0.0193%）→ 未通过（诊断）；300 与 301 同为 0.28%，边界对齐全 | image-diff 0；parity 1 | `EV/diff/harbor-300.{diff,parity,analysis}.txt`、`EV/diff/analysis/`、`EV/edge/diff-301.txt`、`parity-301.txt` |
| A13 | 旧/新 lighthouse 对照 | `$XGC image-diff EV/legacy-gpu/lighthouse-350-r1.png EV/xgc-gpu/voyage-895-r1/frame-895.png`；`$XGC parity <旧> <新>` | 差异 3785/921600（0.41%）`mean_abs=0.01 max=138`；结构 325（0.0353%）= 轮廓 207 + 内部 118（0.0128%）；过 gate（≤0.5% / ≤2%）；严格 parity 内部 → 未通过（exit 1，诊断） | image-diff 0；parity 1 | `EV/diff/lighthouse-895.{diff,parity,analysis}.txt`、`EV/diff/analysis/` |
| A14 | 旧端 CPU 回放（无 GPU） | `$LEGACY --headless --frames 300 --input-script inputs/harbor-300.json --report ... --dump-scene ... xgc/acceptance/real-project/LanternHarbor`；301、lighthouse-350 同理 | harbor-300 `ok=true bodies=3 colliders=3 input_events=7 audio={active:3,available:false,cached_clips:1,failed_clips:0}`；harbor-301 `input_events=8`；lighthouse-350 `bodies=1 colliders=1 input_events=12`；旧端 `--headless` 音频设备不可用（`available:false`） | 0 | `T/legacy-cpu/`、`EV/edge/legacy-cpu/`、`T/legacy-gpu/*.json`（含 CPU 字段） |
| A15 | XGC CPU 回放（原生 / 整包，**task-10 修复后**） | `$PLAYER $T10/migrated/LanternHarbor 895 --replay inputs/voyage-895.input $T10/replay-native`；`$PLAYER $T10/deliverable/package 895 --replay inputs/voyage-895.input $T10/replay-cooked` | 均退出 0，`frames=895 entities=19 scripts=2 hash=ae1dbd92756eec12`；两者 trace **逐字节全等**（895 行、含 PCM；`cmp` 0 行，SHA-256 `7e0f9409…`）；cooked 日志 0 条 `audio:`；PCM 非零区间 `[35,82] [153,200] [278,325] [615,658] [735,778] [875,895]`、活跃 253 步、`sum(pcm_nonzero)=201703`；日志除命令行外逐字节相同 | 0 / 0 | `T10/logs/replay-{native,cooked}.log`、`T10/replay-{native,cooked}/trace.txt`、`EV/task10-g1/repro-task10-g1b/`；修复前对照 `EV/task10-g1/red-old/` |
| A16 | 组包 / 冻结（**task-10 修复后**） | `$XGC check $T10/drill/source-v1`；`$XGC pack $T10/drill/source-v1 $T10/drill/release/package`；独立副本 → `frozen/package` | `pack: 39 个文件（含 2 个 XGCB 世界）`；包清单 **40 文件**（含 `cook.json`）聚合摘要 **`7fbb0473…`**；`Resources/Audio/` 含 `bell.wav`、`bell.wav.meta`、`tide.wav`、`tide.wav.meta`（2 WAV + 2 meta） | 0 / 0 | `EV/drill/freeze-v1.{manifest.json,sha256}`、`EV/drill/logs/01,02-*.log`、`EV/task10-g1/package-audio/` |
| A17 | 冻结 / 发布 / 回滚 / 恢复 / 篡改演练 | `python xgc/acceptance/m6-real/publish_rollback_drill.py --xgc $XGC --player $PLAYER --migrated $T10/migrated/LanternHarbor --inputs xgc/acceptance/real-project/inputs --work <新目录>` | 13 步、16 条断言全 PASS（`all_assertions_pass=true`）；详见 §6 | 0（总） | `EV/drill/drill-summary.json`、`EV/drill/logs/01–13-*.log`、`EV/drill/*.{manifest.json,sha256}`、`EV/drill/replays/*/trace.txt`、`T10/drill/` |
| A18 | 跨时间复跑（**task-10 修复后**） | `TS=task10-g1b bash xgc/acceptance/m6-real/repro.sh` → `repro-task10-g1b` | 生成→旧检→dry-run→迁移→check→原生回放→pack→整包回放→drill 全 exit 0；全 trace（含 PCM）逐字节相同；WAV=2 且 audio 失败=0；迁移树 41 文件摘要 `5ae02e41…` 与首轮相同；freeze 包 `7fbb0473…`、候选/发布 v2 `81c63dac…` 一致；drill 13 步 / 16 断言全过 | 0 | `tmp/xgc-m6-real/repro-task10-g1b/`（`exit-codes.txt`、`logs/`、`replay-native/`、`replay-cooked/`、`deliverable/`、`drill/`）、`EV/task10-g1/repro-task10-g1b/`；历史 `repro-20261218-001329`（G1 修复前）与 `repro-20261218-0109` |
| A19 | 编辑器（无头 / `--ui-shot` / 实窗） | 参数：`xgc/target/debug/xgc-editor.exe --help`；源码 `crates/xgc-editor/src/main.rs`。实窗：`xgc/target/debug/xgc-editor.exe xgc/acceptance/real-project/LanternHarbor-xgc`（02:24:28 启动，等 9 s，窗口标题 `XGC Editor`，PID 29124；`tmp/xgc-m6-g2/capture.ps1` 抓 Win32 窗口 + 桌面截图后结束进程） | 参数：`--help` → stderr `未知或多余的参数：--help` + `用法：xgc-editor [项目目录 | project.xgc | 世界.json] [--trust-native-plugin <DLL SHA-256>:<描述 SHA-256>]…`，退出码 2；**无** `--headless` / `--ui-shot` / `--screenshot` 参数，现有截图测试均为特定样例/夹具的环境变量钩子 → 无头/编辑态截图**仍缺**。实窗：`editor-window.png`（1296×759）显示 Scenes `harbor`/`lighthouse`、Hierarchy（21 实体，HUD 四实体可见）、视口渲染 harbor、状态栏项目路径；`editor-screen.png`（1920×1080）为含窗口位置的桌面截图；`capture.json` 记 PID/标题/矩形/起止时间。**边界**：非无头、无 `--ui-shot`；进程由脚本结束（无退出码）；截图左上角有 DSH 桌面宠物悬浮层（非 XGC 内容，覆盖 Hierarchy 标题一角）；使用 01:55 debug 构建（**不含 task-10 G1 修复**，G1 仅影响 cook 闭包，与编辑态无关） | 2（`--help`）/ 实窗由脚本结束 | `EV/g2-editor-window/{editor-window.png,editor-screen.png,capture.json}`、`tmp/xgc-m6-g2/README.md`；另见 `crates/xgc-editor/src/main.rs`、`src/app/hierarchy_tests.rs:211`、`src/app/native_play.rs:371` |
| A20 | 插件授权 / 篡改拒绝（原生插件） | — | 本项目无原生插件（`Plugins/` 不存在）→ SHA-256 授权、错误摘要拒绝、插件 DLL/描述篡改拒绝 **不适用**；既有插件授权与拒绝证据见 `examples/behaviors-plugin/README.md` 与 CUTOVER 693–699，未在本项目重跑 | N/A | `real-project/README.md`「边界」 |
| A21 | G1 修复的红 → 绿（task-10） | 红：旧 `cook.rs` + 新测试 `cargo test -p xgc-cli --test cooked_publish --locked --offline -j 1`；绿：修复后同命令 + `cargo test -p xgc-asset --locked --offline -j 1` + `cargo build -p xgc-cli --bin xgc` | 红：`running 10 tests`，7 passed / **3 failed**（`script_audio_reference_is_packed_with_the_world`、`script_string_scan_only_follows_real_asset_references`、`script_string_assets_expand_prefabs_and_transitive_scripts`；exit 101）。绿：**10 passed / 0 failed**（exit 0）；`xgc-asset` 14 tests 全过（exit 0）；`xgc` 构建 exit 0（02:45:45）。旧实现行为见 `red-old/`：`pack: 35 个文件`、包 36 文件无 Audio、PCM 全 0、2 条 audio 失败。附加：`cargo clippy -p xgc-asset -p xgc-cli --all-targets --locked --offline -j 1 -- -D warnings`（在 `xgc/` 工作区根）exit 0、0 警告；`tools/check-no-compat.ps1 -Enforce` exit 0、`no new debt` | 红 101；绿 0；clippy 0 | `EV/task10-g1/{red-test.log,green-test.log,xgc-asset-test.log,clippy.log,no-compat.log,build-xgc.log,red-old/}`、`xgc/crates/xgc-cli/tests/cooked_publish.rs:406–568` |

> 所有「通过」项均以退出码 0 + 原始日志/JSON/PNG 为准；`parity` 的两条 exit 1 是严格诊断的**如实失败**，不作为通过项；`A17` 演练中按设计有 4 个非零退出（坏源 pack 1、篡改回放 1×2、缺资产 check 2），由断言核对；`A21` 的红例 exit 101 是预期失败。

## 4. 旧 / 新画面对照（同机、同分辨率、同取景）

**方法**：相同 RTX 2060 / Vulkan / 610.88、1280×720、旧端 `mode=scene` 自动取景；旧端 `--headless --frames N --shot-size 1280x720 --screenshot ... --input-script ...`，XGC 用 895 步同源输入回放在 `--capture 300,560,895` 取帧。harbor 对旧 300 帧 ↔ XGC 第 300 帧；lighthouse 对旧 350 帧 ↔ XGC 第 895 帧（= 灯塔段第 351 步；`S` 274–308 后船静止，旧 350 帧为其前 1 个静止步）。旧端无 `--scene`，灯塔走临时副本改 `entry_scene`。

> 本节的旧/新截图取自 2026-12-17 23:51–23:52（G1 修复前，GPU 窗口内），**task-10 未重拍**（GPU 窗口已结束）。G1 修复只改 `cook` 的依赖闭包（把脚本字符串引用的 WAV 收进包），不改运行时解析、渲染或 HUD；证据：修复前后世界哈希同为 `ae1dbd92756eec12`，原生 GPU trace（`7e0f9409…`）与修复后原生/整包 CPU trace 逐字节相同，HUD 文本与 `frame-*.png` 哈希未变。因此本节对照结论对修复后的包仍成立。

| 对照 | 分辨率 | 差异像素 / 比例 | `mean_abs` | `max` | 结构性（≥8） | 轮廓 / 内部 | `xgc gate` 口径 | `xgc parity` 严格内部线 |
|---|---|---|---|---|---|---|---|---|
| harbor 旧 300 ↔ 新 300 | 1280×720（921,600） | 2610（**0.2832%**） | 0.02 | 143 | 749（**0.0813%**） | 574 / 175（**0.0190%**） | **通过**（结构 ≤0.5%，总差异 ≤2%） | **未通过**（内部 >0.01%） |
| harbor 旧 301 ↔ 新 301 | 1280×720 | 2605（0.2827%） | 0.02 | 143 | 755（0.0819%） | 577 / 178（0.0193%） | 通过 | 未通过 |
| lighthouse 旧 350 ↔ 新 895 | 1280×720 | 3785（**0.4107%**） | 0.01 | 138 | 325（**0.0353%**） | 207 / 118（**0.0128%**） | **通过** | **未通过** |

- 分桶（harbor）：`same=918990 / ±1=1002 / 2–3=464 / 4–7=395 / ≥8=749`；lighthouse：`917815 / 2296 / 720 / 444 / 325`。差异几乎都在 1–7 的低幅带。
- **归因**（`analyze_diff.py` 复刻 `xgc-render/src/diff.rs` 口径，只读、不改阈值）：
  - HUD 矩形 `(24,24)-(444,190)`：harbor 结构 78、内部 **0**；lighthouse 结构 40、内部 **0** → HUD 差异全部是文字抗锯齿的 1–2 px 轮廓带，无内部着色差。
  - 场景：harbor 结构 671 / 内部 175（29 簇）；lighthouse 结构 285 / 内部 118（27 簇）。harbor 内部集中在箱子/码头与阴影（x 849–871、953–961、1006–1007，y 268–345；最大 `Δ=44` 在 (870,274)）与码头/水面交界（x 782–845，y 322–337）；船体区域（x 380–800 附近）无内部差异；lighthouse 内部集中在塔身/光晕边缘（x 577–593，y 272–276）、栈桥/水面交界（x 385–446，y 482–522）与水面高光（x 735–742、837–841，y 469–490；最大 `Δ=25` 在 (387,522)）。均为动态物体位置/软阴影/抗锯齿覆盖的 1–2 像素差，无大片区域、无几何缺失或材质错配。
  - 裁剪图：`evidence/diff/analysis/{harbor-300,lighthouse-895}-{interior-bbox,hud}-{old,new}.png`。
- **视觉结论**：并排观察旧/新整图与裁剪图，场景构图、相机、灯光、材质颜色、模型、HUD 布局与文案一致；肉眼可见差异仅为 HUD 文字边缘与箱子/码头/水面处 1–2 px 的阴影/抗锯齿带。因此按 `xgc gate` 端到端口径记 **通过**；按 `xgc parity` 严格内部线（0.01%）记 **未达**（同因，不抬线）。旧端 300 帧与 301 帧两轮对照均 0.28%，说明第 300/301 帧对齐正确（300 帧旧端丢 `D up`，两端口径同为「D 仍按住」）。

**HUD 文案同步核对**（`--capture` 导出 `*.hud.txt`，原生与 cooked 逐字节一致）：第 300 步 `Title="LANTERN HARBOR"`、`Score="Lanterns 3/3  Cargo 0/2"`、`Hint="Return to the dock and press E"`、`Button="Cast Off"`；第 560 步 `Title="LIGHTHOUSE POINT"`、`Score="Lanterns 0/2  Beacon dark"`、`Hint="WASD to sail. Gather 2 lanterns, then return to the pier and press E."`、`Button="Light the Beacon"`；第 895 步 `Title="LIGHTHOUSE POINT"`、`Score="Lanterns 2/2  Beacon lit"`、`Hint="Voyage complete. The harbor is safe tonight."`、`Button="Light the Beacon"`。Lua 日志：`Harbor: voyage started` → `collected lantern 1/3..3/3` → `cast off to the lighthouse` → `Lighthouse: arrived at the point` → `collected lantern 1/2..2/2` → `Lighthouse: beacon lit! voyage complete`。

## 5. 回放、确定性与音频闭包（G1 已修复）

**回放路线（895 步）**：

| 入口 | 终态 | 世界哈希 | trace SHA-256 | 说明 |
|---|---|---|---|---|
| 原生 GPU（r1=r2，23:52，G1 修复前） | `frames=895 entities=19 scripts=2` | `ae1dbd92756eec12` | `7e0f94097acbe9750bc9560c54e09c72da5e34d7ef1f842f14ad4d7cdd933b39` | 基线（`EV/xgc-gpu/voyage-895-r1/trace.txt`） |
| 原生 CPU（02:47，G1 修复后） | 同上 | `ae1dbd92756eec12` | `7e0f9409…`（与 GPU 逐字节相同） | `EV/task10-g1/repro-task10-g1b/trace-native.txt` |
| 整包 CPU（02:47，G1 修复后） | 同上 | `ae1dbd92756eec12` | `7e0f9409…`（**与原生逐字节全等，含 PCM**） | `EV/task10-g1/repro-task10-g1b/trace-cooked.txt`；`EV/drill/replays/v1/trace.txt` |
| 整包 GPU（r1=r2，00:01，**G1 修复前**） | 同上 | `ae1dbd92756eec12` | `f7228764e4b5d09a6768cc2637746e835257ab23d1c02ab3782724e75c0cdb78` | 仅 PCM 列为 0（旧包无 Audio）；仅保留作修复前对照 |
| 原生与整包 GPU（2026-12-26，XGCB v9） | 同上 | `ae1dbd92756eec12` | `7e0f9409…` | [两路文件与参考摘要](../s1/evidence/xgcb-20261226/harbor.json)，含 PCM |

- **G1 修复后一致性**：原生与整包 CPU 回放的 895 行 trace **逐字节全等**（含步号/场景代际/场景/实体数/世界哈希/`pcm_samples`/`pcm_nonzero`/`pcm_hash`）；`cmp` 0 行；两者日志除首行命令行外逐字节相同；cooked 日志 0 条 `audio:`。`pcm_samples` 每步 800；`pcm_nonzero` 非零区间 `[35,82] [153,200] [278,325] [615,658] [735,778] [875,895]`，活跃 253 步，`sum(pcm_nonzero)=201703`；末行 `895 1 "Scenes/lighthouse.ron" 19 ae1dbd92756eec12 800 799 1bf6eb7123965ced`。
- **音频触发映射（原生 = 修复后 cooked）**：`trace.txt` 的 PCM 非零区间与实体数下降帧 35/153/278/615/735/875 一一对应——35–82、153–200、278–325（港湾拾灯 3 次，`harbor.lua:74` `bell.wav` 0.8/1.0，各 48 步）、615–658、735–778（灯塔岬拾灯 2 次，`lighthouse.lua:73` `bell.wav` 0.8/1.1，各 44 步）、875–895（点亮信标，`lighthouse.lua:95` `bell.wav` 0.9/0.75，被 895 步截断为 21 步）。`harbor.lua:93` 在启航帧（545）先 `play_sound(tide.wav,0.7,0.8)` 再 `harbor.lua:95 load_scene`，场景切换会重置音频（`xgc/crates/xgc-host/tests/scene_switch.rs:90` 断言切换后 `audio_samples` 全零），因此第 545 步 PCM=0、`tide.wav` 采样不出现；但 `tide.wav` 已被收进包，读取成功（修复前 cooked 日志的 `audio: 读取 Resources/Audio/tide.wav 失败` 不再出现）。
- **重复与跨时间确定性**：XGC GPU r1=r2（trace、3 张 PNG、3 份 HUD、`gpu.txt` 逐字节相同）；旧端 r1=r2 PNG 逐字节相同；四次迁移产物（23:48 / 00:13 / 01:09 / 02:47）逐文件 SHA 相同（41 文件树摘要 `5ae02e41b4141a27dc479388e561f639657560a62a867f9b6cea9f5c4d46b30f`，按 `sha256  relpath` 行排序后拼接再 SHA-256，不含空锁文件）；冻结包 `7fbb0473…`、候选/发布 v2 `81c63dac…` 在两次独立复跑中一致；`repro-task10-g1b` 的 native/cooked trace 与 23:52 原生 GPU trace 相同。

**G1：修复内容（task-10，2026-12-18）**

- **修复前症状**：`xgc pack` 只按组件 schema 的资产引用（及预制体/材质/glTF 外链）收文件；`LanternHarbor` 的 2 个 WAV 只出现在 Lua 的 `play_sound("Resources/Audio/…")` 字符串里，不被扫描 → 包 36 文件、无 `Resources/Audio/`；整包回放 PCM 全零 + `bell.wav`/`tide.wav` 两条 `audio:` 读取失败（`evidence/task10-g1/red-old/`；旧端 `audio_refs=0` 说明旧格式本身也没有声明式音频引用，旧端运行时直接读项目目录，故只有 XGC 整包暴露此缺口）。
- **实现**（`xgc/crates/xgc-asset/src/cook.rs`，`dependency_closure` 的脚本字符串扫描；`cook` 与 `pack` 共用）：先由场景/预制体组件引用得到可达 `.lua` 脚本（含预制体内脚本，经 `read_prefab` 递归）；读取脚本文本，按字符串字面量扫描（跳过注释），只保留「带已知资产扩展名（`wav`/`mat`/`png`/`ppm`/`prefab` 等，与 `EXTENSIONS`/`is_source_asset` 同源白名单）、不含 `guid://`/绝对路径/`..` 的候选」；用 `normalize_project_relative` + `resolve_read_path`（项目根直命中、再 `search_paths` 兜底）解析，只收**真实存在**且能落到项目相对路径的文件；对 `Script` 引用本身保持原有 `referenced_paths` 闭包。**不是**对 `play_sound` 做特判，也不扫描任意字符串/不变更运行时解析（脚本仍是路径字符串；`play_sound` 行为、`AudioStage` 读取与 `AssetPaths::resolve` 未改）。
- **红 → 绿**：新增 3 个测试（`xgc/crates/xgc-cli/tests/cooked_publish.rs:406–568`）——`script_audio_reference_is_packed_with_the_world`（`play_sound("Resources/Audio/ding.wav")` → 包 3 文件、含 WAV）、`script_string_scan_only_follows_real_asset_references`（`mat` 纳入；`notes.txt`、缺文件、`guid://`、`play_sound` 特判式任意字符串均不收）、`script_string_assets_expand_prefabs_and_transitive_scripts`（预制体脚本字符串 + 脚本间 `require` 传递 + 注释里的假引用）。旧实现下 3 个新测试失败（7 passed / 3 failed，exit 101，`red-test.log`）；修复后 10/10 通过（`green-test.log`）；`xgc-asset` 14 tests 通过（`xgc-asset-test.log`）；`cargo build -p xgc-cli --bin xgc` exit 0（`build-xgc.log`）。
- **修复后 `LanternHarbor` 实测**：`pack: 39 个文件（含 2 个 XGCB 世界）`；包 40 文件，新增 `Resources/Audio/{bell.wav,bell.wav.meta,tide.wav,tide.wav.meta}`（源与包逐字节相同，WAV 哈希见 §9）；`cook.json` 的 `files` 表含 40 项；整包回放 trace 与原生全等、0 条 audio 失败、哈希 `ae1dbd92756eec12`（§3 A15/A16、§6）。
- **边界（仍开放，不夸大）**：只识别**字面量字符串 + 资产扩展名白名单**；运行时拼接路径 / 变量中的路径 / 非资产扩展名文件不会入包（`--check` 对脚本字符串也不做存在性校验；最小复现：把 `play_sound("Resources/Audio/" .. name)` 改为动态拼接后 `pack` 不会收对应 WAV，`audio:` 读取失败会重新出现）；未改旧端（`audio_refs=0` 不变）；未给 `cook` 增加项目级显式音频清单。G1 的「整包无音频」缺口已关闭，上述是扫描策略的已知边界。
- **旧/新状态一致**：旧端 harbor-300 `--dump-scene` 的 `Boat` 位置为 `(3.3833337, 0.35, -0.08333339)`，与输入解析值 `bx=3.3833333, bz=-0.0833333` 相符（Y 恒 0.35 为水面航行高度）；旧端 dump 中 `Crate.A/B` 位于 `(-6.6, 0.7, 2.75)` / `(-4.6, 0.7, 2.85)`（与场景摆放一致、物理静止）。XGC 侧不导出逐实体位置（trace 只含场景代际/实体数/哈希/PCM），位置与视觉一致性由旧端 dump、Lua 路标、HUD 文本、画面差异（§4）与 300/301 边界对照综合核对。旧端 300 帧与 301 帧 `input_events=7/8` 的边界已复验（§4）。旧端 CPU 的 `audio.available=false` 是旧端无音频设备，`cached_clips=1` 只加载到 1 个 clip；新端原生/整包回放 6 段非零 PCM 均为 `bell.wav`（港湾拾灯 3 次 + 灯塔岬拾灯 2 次 + 点亮信标 1 次），音频触发映射见上条。旧端 dump 的静态场景哈希不可跨引擎直接比，本任务以画面、位置、HUD、事件与轨迹列对表为准。
- **历史对照**：修复前整包 CPU/GPU 回放证据（PCM 全 0、2 条 audio 失败、整包 trace `f7228764…`）保留在 `EV/task10-g1/red-old/`、`EV/cooked/`、`EV/edge/cooked/` 与 `T/edge/cooked/`；修复前 drill 在 `EV/drill-pre-g1/`（旧包 36 文件、`84dad624…` / `ade6e94d…`）。当前有效证据为 `EV/task10-g1/`、`EV/drill/`、`T10/`。

## 6. 冻结 / 发布 / 回滚 / 篡改拒绝演练

**工具链事实**（命令真相源：`xgc/crates/xgc-cli/src/main.rs`、`xgc/crates/xgc-asset/src/cook/publish.rs`、`xgc-host/src/cooked.rs`）：

- XGC CLI **没有** `build` / `publish` / `rollback` / `freeze` 子命令；「发布」= `xgc pack`（整项目 → 输出目录，含 XGCB 世界、`cook.json` 清单与文件表），「回滚」= 用上一版包替换当前输出目录；`xgc run-cooked` / `xgc-player <包>` 读取并逐字节校验包内文件。
- `pack` 的发布事务：在输出父目录持 `.xgc-pack.lock`；先把旧输出改名为同级 `.xgc-pack-previous-<输出名>`（并在旧输出内放空标记目录 `.xgc-pack-transaction`），暂存目录完成后换上；成功则回收 previous；失败保留上一版；启动时 `recover_locked` 处理「output 缺失 + previous 存在」的已中断状态（校验后换回）。因此「冻结」按 `check` → `pack` 到新目录 → 独立冻结副本 + manifest/SHA-256 实施；**v1 冻结副本与 v2 发布包并存**构成一个版本周期，回滚即用冻结副本替换当前包。
- 本演练未单独使用 `xgc cook` / `xgc run-cooked`：`pack` 内部走同一套 `cook` 管线，回放用 `xgc-player <包>` 覆盖 cooked 入口。

**演练步骤（`publish_rollback_drill.py`，`repro-task10-g1b/drill`，2026-12-18 02:47:41–02:47:47，CPU，G1 修复后）**：

| # | 步骤 | 命令 | 退出码 | 结果与断言 |
|---|---|---|---|---|
| 1 | `freeze-check-v1` | `$XGC check drill/source-v1` | 0 | `problems=0` / `check: OK` |
| 2 | `freeze-pack-v1` | `$XGC pack drill/source-v1 drill/release/package` | 0 | `pack: 39 个文件（含 2 个 XGCB 世界）`；清单 **40 文件**（含 `cook.json`，含 2 WAV + 2 meta）、摘要 **`7fbb0473efb294497fa16132836b59ad107cb3b201b472f217c07042e33d1265`**；复制到 `frozen/package` |
| 3 | `replay-v1` | `$PLAYER drill/frozen/package 895 --replay inputs/voyage-895.input drill/replays/v1` | 0 | `hash=ae1dbd92756eec12`；trace `7e0f9409…`（与原生相同）；末行 `895 1 "Scenes/lighthouse.ron" 19 ae1dbd92756eec12 800 799 1bf6eb7123965ced`；日志 0 条 `audio:` |
| 4 | `pack-v2-candidate` | 复制 `source-v1` → `source-v2`（改 `Scripts/lighthouse.lua` 两处完成文案追加 ` [v2]`）；`$XGC pack drill/source-v2 drill/candidate-v2/package` | 0 | 候选包清单 40 文件、摘要 **`81c63dacfa5cc175c5acbc2d50dd2841ce415049a7449371c3e52dc7323b7abc`** |
| 5 | `replay-v2-candidate` | `$PLAYER drill/candidate-v2/package 895 --replay … drill/replays/v2-candidate` | 0 | `hash=8e7aad9759e1b36a`；trace `49aa44a6…`；日志含 `Lighthouse: beacon lit! voyage complete [v2]`；HUD 含 `[v2]` |
| 6 | `release-v2-replace` | `$XGC pack drill/source-v2 drill/release/package`（输出已存在） | 0 | 成功替换；事后 `exists=true, marked=false, previous_exists=false, lock_exists=true`（旧包回收、无 marker/previous 残留）；摘要 `81c63dac…` == 候选 |
| 7 | `replay-v2-released` | `$PLAYER drill/release/package 895 --replay … drill/replays/v2-released` | 0 | `hash=8e7aad9759e1b36a`，v2 文案可见，trace `49aa44a6…` |
| 8 | `replay-v1-rollback` | 用 `frozen/package` 替换 `drill/release/package`；`$PLAYER drill/release/package 895 --replay … drill/replays/v1-rollback` | 0 | 包摘要 == 冻结 `7fbb0473…`（40 文件）；`hash=ae1dbd92756eec12`；无 `[v2]`；trace == 冻结回放 `7e0f9409…` |
| 9 | `recovery-broken-pack` | 模拟中断：`release/package` → `release/.xgc-pack-previous-package` 并置 `.xgc-pack-transaction` 标记；`$XGC pack drill/source-broken drill/release/package`（`source-broken` = `source-v1` 删 `Resources/Models/boat.glb`） | 1（预期） | 失败日志：`烹饪失败：场景 Scenes/harbor.ron：实体 6 render.mesh.model guid://afa01e6052b23147b115628df99da8b3：… 对应的文件不存在：…\source-broken\Resources\Models\boat.glb`；事后 `exists=true, marked=false, previous_exists=false`，摘要 == 冻结 `7fbb0473…`（自动恢复上一版） |
| 10 | `replay-v1-recovered` | `$PLAYER drill/release/package 895 --replay … drill/replays/v1-recovered` | 0 | `hash=ae1dbd92756eec12`；trace `7e0f9409…`（恢复出的 v1 可运行） |
| 11 | `tamper-script-replay` | 包副本 `Scripts/bob.lua` 追加 `-- tampered by m6-real drill`；`$PLAYER <tampered> 895 --replay …` | 1（预期） | `cooked 文件校验失败：文件内容变化：Scripts/bob.lua`；未执行 |
| 12 | `tamper-world-replay` | 包副本 `Worlds/scenes/harbor.xgcb` 末尾追加 `\x00tampered`；`$PLAYER <tampered> 895 --replay …` | 1（预期） | `cooked 文件校验失败：文件内容变化：Worlds/scenes/harbor.xgcb` |
| 13 | `tamper-project-check` | 项目副本删 `Resources/Models/lantern.glb`；`$XGC check <tampered>` | 2（预期） | `check: project=LanternHarbor scenes=2 entities=43 prefabs=1 scripts=3 assets=18 problems=6`；6 条 `[asset.missing]`（harbor 实体 9/10/11、lighthouse 实体 27/36/37，`guid://fb27716111e6eb334f4f9bc5551de430` 对应 `Resources/Models/lantern.glb` 不存在） |

`drill-summary.json`：13 步；16 条断言全 `true`（`freeze_*`、`candidate_*`、`release_v2_*`、`rollback_*`、`recovery_*`、`tamper_*`）；`all_assertions_pass=true`；SHA-256 `9ac84b586586fec37c55960c34175990abb5af176daa1499d96ddcd92b75edf3`。演练脚本的 2 次历史失败（`T/drill-attempt1`：回放输出父目录不存在；`T/drill-attempt2-wrong-frames`：篡改用例误传 60/20 帧被 player 以「无头帧数须与回放的 895 步相等」拒绝，非真实篡改拒绝）保留未删。**修复前**的 drill（旧包 36 文件、`84dad624…` / `ade6e94d…`、整包 trace `f7228764…`）保留在 `EV/drill-pre-g1/`，作为 G1 红例对照；当前有效 drill 为 `EV/drill/`。

**与 §15.6 回滚四条对照**：

| §15.6 要求 | 本次证据 / 说明 |
|---|---|
| 旧仓库 tag 永久保留，可随时构建旧引擎 | 旧仓库 tag/历史不在本任务写入范围；旧端二进制由 `7da5eba` 构建（`tmp/xgc-m6-samples-next/actual-7da5eba/legacy-build/`，`build.exit.txt=0`），本任务未重建旧引擎。 |
| 迁移输出到新目录，旧项目不动 | `migrate` 只读 `xgc/acceptance/real-project/LanternHarbor`，产物写到 `tmp/.../migrated/LanternHarbor`；跨时间复跑生成同源树、迁移树 41 文件逐文件一致（源未被迁移改写；`generate.py` 重建的是同一字节内容）。 |
| 新引擎发布包与旧包并存一个版本周期 | 冻结副本 `drill/frozen/package`（v1，40 文件）与 `drill/release/package`（v2，40 文件）并存；回滚即用冻结 v1 覆盖发布位。**未做**「旧引擎产物包」与 XGC 包的同位并存/切换（旧引擎 `--build` 产物布局与 XGC 包不同，CUTOVER 未要求旧包格式共存，此项按「上一稳定版本 = 冻结的 XGC v1 包」实施）。 |
| 回滚演练写进 M6 出口，不靠「应该能回」 | 本文件 §6 + `publish_rollback_drill.py` + `evidence/drill/`（13 步、16 断言、摘要/回放/日志）；回滚后回放 trace 与冻结回放逐字节相同，且 v2 与 v1 的 trace 可区分（`49aa44a6…` vs `7e0f9409…`）。 |

**插件显式 SHA-256 授权 / 篡改拒绝**：`LanternHarbor` 无原生插件（无 `Plugins/`、`project.xgc` 无原生插件声明），不适用 `--trust-native-plugin` 与 `xgc pack` 的插件门禁；包内脚本/世界篡改与项目缺资产已按上表演练。原生插件授权的既有证据（BehaviorsDemo，DLL/描述双 SHA-256、错误摘要与篡改均退出 1，重打包退出 2）见 `examples/behaviors-plugin/README.md` 与 CUTOVER 693–699，本任务未重复执行。

## 7. 缺口、最小复现与未完成项

| 编号 | 缺口 | 最小复现 / 证据 | 影响 | 处置 |
|---|---|---|---|---|
| G1 | ~~`pack` 不收录脚本字符串引用的 WAV~~ **已修复（task-10，2026-12-18）**；残留边界：仅字面量 + 资产扩展名白名单，动态拼接路径 / 非资产扩展名不扫描 | 修复前红例：`EV/task10-g1/red-old/`（`pack: 35 个文件`、PCM 全 0、2 条 audio 失败）、`red-test.log`（3 失败）；修复后：`green-test.log`（10 通过）、`pack: 39 个文件`、`EV/task10-g1/`、§5。残留边界可把 `play_sound("Resources/Audio/" .. name)` 改为动态拼接后 `pack` 验证（本任务未另写自动化测试）；`--check` 仍不校验脚本字符串存在性 | 修复前：整包无事件音；修复后：真实项目音频闭包完整，PCM 与原生逐行相等、0 条 audio 失败 | 修复代码：`xgc/crates/xgc-asset/src/cook.rs`；测试：`xgc/crates/xgc-cli/tests/cooked_publish.rs:406–568`；说明见 §5。动态拼接/显式清单留作后续增强（未改运行时解析） |
| G2 | 通用 `--headless` 与使用生产 Renderer 的只读 `--ui-shot --ui-size WxH` 视口截图已补，原生窗口交换链、真实操控和 present 仍开放（实窗证据见 §3 A19） | `xgc-editor.exe <项目> --ui-shot <PNG> --ui-size WxH`；三档迁出项目视口截图与哈希见 `evidence/g2-editor-ui-shot/README.md` | 通用无头打开、三档面板排版和无头视口渲染均实测退出 0；原生窗口与 present 尚未关闭 | 保留现有实窗证据，后续补原生交换链、操控和 present |
| G3 | 严格 parity 内部线未达 | `xgc parity <old> <new>` → exit 1；内部 175（0.0190%）/ 118（0.0128%）> 0.01% | 严格视觉对等诊断不通过；`gate` 端到端口径通过；差异为 HUD 文字边与动态物/阴影 1–2 px 带 | 不抬线；§4 归因；待渲染侧评估 MSAA/软阴影差异是否需进一步对齐 |
| G4 | 零分配 / XG-Bench 中档预算未在本任务运行 | — | §15.5 第 3、4 条（零分配 / bench 部分）不由本任务证明 | 依赖 m2 / m5 / 引擎回归与 CI 记录；本任务未跑任何 release 基准 |
| G5 | 旧端无 `--scene`，lighthouse 对照用临时改 `entry_scene` 的副本 | `T/legacy-lighthouse-entry/`；XGC 取 895 步中的灯塔段（相对第 351 步，船静止） | 对照存在 1 个静止步差；旧/新构图与 HUD 一致，差异 0.41% | 方法已记录，不冒充同帧；旧端源码未改 |
| G6 | 无原生插件、无 `--plugin-map` | 项目无 `Plugins/` | 插件授权/映射不在本项目范围 | 引用既有 `examples/behaviors-plugin` 证据；`--plugin-map` 不适用 |
| G7 | `repro.sh --with-gpu` 整条脚本未作为单次调用验收 | 默认 CPU 路径已实测，GPU 步骤分开执行 | 12 月 26 日的独立播放器已完成 G1 修复后原生和整包 GPU 回放，见 §5 | 完整脚本还需要旧端二进制与独占 GPU |
| G8 | 旧端 `--check`/`--headless` 写仓库外 `%APPDATA%\XGameEngine\logs\Editor.log` | 旧引擎行为 | 不影响仓库状态；复跑会写用户目录日志 | 如实记录；未改旧端 |
| G9 | `xgc-player.exe` 在 task-10 未重建 | `cargo build -p xgc-player` → `failed to remove xgc/target/debug/xgc-player.exe: 拒绝访问`（另一 agent 的 37255 步 probe 占用）；`EV/task10-g1/build-player.log` | 本轮未改 `xgc-player`/`xgc-host` 读包路径；现有 player 读新包、验 SHA、回放均正常 | 已如实记录；不影响 G1 结论（WAV 闭包由包清单与 CPU 回放验证） |

本次未做旧引擎产物包与 XGC 包的同位切换。原生编辑器窗口交换链、真实视口操控和 present 仍需正式验收。项目无原生插件，插件授权另有专项测试。

## 8. 割接状态与项目来源

[独立真实项目 LanternHarbor](../../CUTOVER.md#独立真实项目-lanternharbor)与[验收索引](../README.md)已收录本项目。原始工程和生成方式见[项目说明](../real-project/README.md)。当前未满足的条件见[割接表](../../CUTOVER.md#仍开放的割接条件)。

## 9. 可复跑与证据索引

### 复跑

```sh
# 纯 CPU（约 30 s；生成→旧检→dry-run→迁移→check→原生回放→pack→整包回放→drill）
# 输出 tmp/xgc-m6-real/repro-<时间戳>/；已存在则拒绝；不覆盖历史回执。
# task-10 后默认分支含：全 trace（含 PCM）逐字节相同断言、WAV=2 且 audio 失败=0 断言。
TS=task10-g1b bash xgc/acceptance/m6-real/repro.sh

# 追加 GPU 分支（旧/新截图 + image-diff + parity + 整包 GPU 回放）：需独占 GPU 与旧端二进制
bash xgc/acceptance/m6-real/repro.sh --with-gpu

# 单独跑冻结/发布/回滚/篡改演练（输出目录必须不存在；G1 修复后实测见 evidence/drill）
python xgc/acceptance/m6-real/publish_rollback_drill.py \
  --migrated tmp/xgc-m6-real/repro-task10-g1b/migrated/LanternHarbor \
  --inputs xgc/acceptance/real-project/inputs \
  --work tmp/xgc-m6-real/<新时间戳>/drill

# 差异归因（只读 PNG，写 --out 目录；需 Pillow，可用 load_workspace_dependencies 的 Python）
python xgc/acceptance/m6-real/analyze_diff.py \
  --old ev/legacy-gpu/harbor-300-r1.png --new ev/xgc-gpu/voyage-895-r1/frame-300.png \
  --out tmp/xgc-m6-real/<新时间戳>/diff-analysis --name harbor-300
```

- 旧端二进制默认路径 `tmp/xgc-m6-samples-next/actual-7da5eba/legacy-build/target/debug/xgame-editor.exe`（可用 `LEGACY_EDITOR=…` 覆盖；缺失时 `repro.sh` 打印 SKIP 旧端步骤，仍完成 XGC 侧闭环）。
- 环境变量：`XGC`、`PLAYER`、`LEGACY_EDITOR`、`TS`、`OUT`（见 `repro.sh` 头部）。
- `repro.sh` 已实测记录：**`tmp/xgc-m6-real/repro-task10-g1b/`**（task-10 修复后：`exit-codes.txt` 12 行 = 9 条命令 `exit=0` + 3 条 OK，SHA-256 `b767dc6b…`；`logs/` 9 份；`replay-native/trace.txt` = `replay-cooked/trace.txt` = `7e0f9409…`；`deliverable/package/` 40 文件；`drill/` 13 步全过）；此前基线 `tmp/xgc-m6-real/repro-20261218-001329/`（G1 修复前）与 `tmp/xgc-m6-real/repro-20261218-0109/`（M4 后、G1 前）保留。它只写 `tmp/xgc-m6-real/repro-<TS>/`，并确定性重建 `xgc/acceptance/real-project/{LanternHarbor,inputs}`（README 位于上一级，不会被清）。
- 覆盖说明：`repro.sh` 的默认 CPU 分支**不**包含 GPU 截图/diff（`--with-gpu` 才追加）；§3–§6 的 GPU 结果来自 2026-12-17 23:48–00:13 的原始运行（G1 修复前），证据固化在 `evidence/`；`drill` 脚本不覆盖已存在 `--work`；`repro.sh` 不覆盖已存在时间戳目录。`publish_rollback_drill.py` 对子进程输出显式按 UTF-8 解码（避免非 UTF-8 locale 下把中文错误文本读成乱码）。

### 证据索引

- 固化证据（随仓库）：`xgc/acceptance/m6-real/evidence/`
  - **`task10-g1/`**（task-10 G1 红/绿与修复后验证）：`README.md`、`hashes.txt`、`red-old/`（旧包 35/36 文件、PCM 全 0、2 条 audio 失败、旧 trace `f7228764…`）、`red-test.log`、`green-test.log`、`xgc-asset-test.log`、`build-xgc.log`、`build-player.log`、`g1-manual/`、`package-audio/`（包内 2 WAV + 2 meta + `cook.json` + 40 文件清单）、`repro-task10-g1b/`（`exit-codes.txt`、`logs/`、`trace-{native,cooked}.txt`、`deliverable-package.manifest.json/.sha256`、`drill-summary.json`）。
  - **`drill/`**（task-10 修复后）：`drill-summary.json`、`freeze-v1` / `candidate-v2` / `release-v2` / `rollback-v1` / `recovered-v1` 的 `.manifest.json` + `.sha256`、`logs/01–13`、`replays/{v1,v2-candidate,v2-released,v1-rollback,v1-recovered}/trace.txt`。
  - **`drill-pre-g1/`**（历史）：G1 修复前的 drill（旧包 36 文件、`84dad624…` / `ade6e94d…`、整包 trace `f7228764…`），仅作对照。
  - **`cooked/`**（历史，G1 修复前）：整包 GPU 回放 `voyage-895-r{1,2}/`（3 PNG + 3 HUD + trace `f7228764…` + gpu.txt）；图像/HUD 有效，trace PCM 为 0 属修复前。
  - **`xgc-gpu/voyage-895-r{1,2}/`**：XGC 原生 GPU 回放（trace `7e0f9409…`、PNG、HUD、gpu.txt）。
  - **`legacy-gpu/`**：旧端 harbor-300 与 lighthouse-350 各 2 次 PNG+JSON（r1=r2）。
  - **`diff/`**：`harbor-300`、`lighthouse-895` 的 `.diff.txt` / `.parity.txt` / `.analysis.txt` 与 `analysis/` 裁剪图；`edge/` 另有 301 的 diff/parity。
  - **`g2-editor-window/`**：独立项目编辑器实窗截图与 `capture.json`（G2）。
  - **`edge/`**（历史，G1 修复前）：`gpu-batch.log`、`exit1-redirect-repro.txt`、`diff-301.txt`、`parity-301.txt`、`legacy-gpu/`（旧端 300/301 复跑）、`legacy-cpu/`（旧端 301 CPU）、`xgc-gpu/`（XGC 300/301 单场景回放）；`gpu-timeline.txt` 为批次 1 时间线。
- 原始运行目录（验收机，`tmp/` 不入库）：`tmp/xgc-m6-real/20261217-2348/`（首轮，G1 修复前）；`tmp/xgc-m6-real/repro-20261218-001329/`、`repro-20261218-0109/`（历史）；`tmp/xgc-m6-real/task10/`（编辑备份、红/绿日志、g1 手工验证、`red-old/`）；**`tmp/xgc-m6-real/repro-task10-g1b/`**（task-10 修复后完整复跑与 drill）；`tmp/xgc-m6-g2/`（G2 实窗抓取脚本）。
- 项目与迁移：`xgc/acceptance/real-project/{generate.py,README.md,LanternHarbor/,LanternHarbor-xgc/,inputs/,migration/}`。
- 脚本：`xgc/acceptance/m6-real/{repro.sh,publish_rollback_drill.py,analyze_diff.py}`；修复代码与测试：`xgc/crates/xgc-asset/src/cook.rs`、`xgc/crates/xgc-cli/tests/cooked_publish.rs`。

### 关键哈希速查

| 对象 | SHA-256 / 值 |
|---|---|
| 迁移产物树（41 文件，不含空锁；`sha256  relpath` 行排序后拼接的 SHA-256） | `5ae02e41b4141a27dc479388e561f639657560a62a867f9b6cea9f5c4d46b30f`（23:48 / 01:09 / 02:47 与 `real-project/LanternHarbor-xgc/` 全部相同；旧版 README 记的 `5ba23d29…` 为口径差异，已按此可复算口径统一） |
| `project.xgc` | `63f05aa5ba9f4b3bc923a3695e19fb4834eae0659f7505f6bce6788ae43e46c2` |
| `entity-id-map.json` | `674447aa267634092a3133b68c9a0750e47c00fadf4a2aca95b95fde1bb04841` |
| 包内 `bell.wav` / `tide.wav`（源=包） | `a15dbfbd648aaee13b0d1b7e126ba6c2c5879103822bc849411a12c9346445a1`（70,604 B） / `f657e665303de701ecb6fb29f809d09edb07c89afa80c2dd243280f1feb8075b`（132,344 B） |
| 包内 `bell.wav.meta` / `tide.wav.meta` | `a9a56cb93e62fa97c708cbaad87c290e1381776f2852bc54b22afe707ec7c3ca` / `159780b1c21e90ebc02bc8db982f958d8bdabc6a6266bb7a27cfacbdaf9a8cb8` |
| `cook.json` | `3efb7bdeb2c7a8500283f28d5b5b7cbd37c5b56f2208eb70956392db51dc8e0b`（5,816 B；`files` 40 项） |
| 冻结 / 回滚 / 恢复包清单（v1，40 文件） | `7fbb0473efb294497fa16132836b59ad107cb3b201b472f217c07042e33d1265` |
| 候选 / 发布 v2 包清单（40 文件） | `81c63dacfa5cc175c5acbc2d50dd2841ce415049a7449371c3e52dc7323b7abc` |
| 历史（G1 修复前）：v1 / v2 包清单 | `84dad624…`（36 文件） / `ade6e94d…`（36 文件） |
| 回放终态世界哈希 | `ae1dbd92756eec12`（v1）；`8e7aad9759e1b36a`（v2） |
| 原生 / 整包 / 回滚 / 恢复 trace（v1） | `7e0f94097acbe9750bc9560c54e09c72da5e34d7ef1f842f14ad4d7cdd933b39`（修复后原生 CPU = 整包 CPU = 原生 GPU = 整包 GPU；v2 为 `49aa44a65f4c33054fee3584a67dd83cd8338f24296bc876ae2292cb226bdbf3`） |
| 历史（G1 修复前）整包 GPU / CPU trace | `f7228764e4b5d09a6768cc2637746e835257ab23d1c02ab3782724e75c0cdb78`（仅 PCM 列为 0） |
| 旧端 harbor-300 PNG（r1=r2） | `6db86309f9940a545dd6991a2ae918bf75c23492b6f81c8d0faedaf0ff5a46e5` |
| 旧端 lighthouse-350 PNG（r1=r2） | `75b16565b398f421b9349b627ec29ecf90bed3f997dacbe9c7740190e828ad08` |
| XGC frame-300 PNG（原生=整包，r1=r2） | `c24c0df569d9ebae56dab279da0a570184ec5b3e8e3025e867a595e02deabd72` |
| XGC frame-560 PNG（原生=整包，r1=r2） | `5d97652e6184f72f60709f1f2503d2e40a02e034f575161c74333412ccdab614` |
| XGC frame-895 PNG（原生=整包，r1=r2） | `ac4db8752b462937b01f6917c1df5cba94d9fe05931a4fb0cb44b89680a8ad1f` |
| task-10 复跑 `repro-task10-g1b` | `exit-codes.txt` `b767dc6b…`；native/cooked trace `7e0f9409…`；freeze `7fbb0473…`；v2 `81c63dac…`；drill-summary `9ac84b58…`；drill 13 步全过 |
| task-10 红/绿证据 | `red-test.log` `a776aecf…`（3 失败）；`green-test.log` `5efb888e…`（10 通过）；`xgc-asset-test.log` `6c076ec7…`（14 通过）；`freeze-v1.manifest.json` `8dc6fb06…`；`candidate-v2.manifest.json` `7e74277b…` |

> 哈希细节与逐字节一致性以 `evidence/`、`tmp/xgc-m6-real/repro-task10-g1b/`、`tmp/xgc-m6-real/task10/` 与首轮 `tmp/xgc-m6-real/20261217-2348/` 中的文件实算为准；本轮对拍全部用 `sha256sum` / Python `hashlib` / `cmp` 逐文件计算。`diff -r` 在 MSYS 下对可执行位/时间戳会误报差异，故以内容 SHA-256 为准。
