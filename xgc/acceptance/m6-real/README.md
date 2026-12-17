# M6 独立真实项目与发布 / 回滚演练（LanternHarbor）

> 本目录是 M6「独立真实项目、完整迁移、冻结、正式发布与回滚」的验收证据、复跑脚本与缺口记录。
> 独立项目本身见 [`../real-project/README.md`](../real-project/README.md)。
> 对应共享任务：`task-5`；对应设计 [`§15.5 割接门禁`](../../../Docs/引擎框架设计.md) 与 [`§15.6 回滚`](../../../Docs/引擎框架设计.md)，以及 [`CUTOVER.md`](../../CUTOVER.md) 494–508（三个独立迁移样例，末尾声明「独立真实项目、完整迁移和冻结、发布及回滚演练仍待验收」）与 653–708（三关回放 / 打包依赖 / 回滚机制）。

## 0. 结论摘要

- **独立真实项目 `LanternHarbor`**（灯港夜航）是为 M6 从零创作的 2 场景、43 实体的完整小游戏：旧 XGameEngine 格式源 → `migrate --dry-run` → `migrate` → `xgc check` **全退出 0**；不是从 XGame / 三个样例 / m2-course 复制（项目构成、玩法与生成器见 [`../real-project/README.md`](../real-project/README.md)）。
- **可玩与可观察结果**：895 步输入（WASD + E）完成两场景，第 545 步启航切入灯塔，终态 19 实体 / 2 脚本 / 哈希 `ae1dbd92756eec12`；HUD 文案、Lua 路标、PCM 采样、世界轨迹均可核对。旧端同机对照两张 1280×720 图**过 `xgc gate` 口径**（总差异 0.28% / 0.41%，结构 0.0813% / 0.0353%）；`xgc parity` 严格内部线（≤0.01%）**未达**（0.0190% / 0.0128%），未调阈值，差异归因见 §4。
- **冻结 / 发布 / 回滚 / 篡改拒绝演练全部通过**：13 步、16 条断言全过（`evidence/drill/drill-summary.json`）：冻结包 `84dad624…` → 发布 v2 `ade6e94d…`（回放 `8e7aad9759e1b36a`）→ 回滚冻结包（回到 `84dad624…` / `ae1dbd92…`）→ 模拟中断后坏源打包失败并自动恢复上一版 → 篡改包内脚本/世界被播放器退出 1 拒绝 → 删模型后 `check` 退出 2。无原生插件，插件 SHA-256 授权**不适用**。
- **已记录缺口（不伪造通过）**：
  - **G1 cooked 音频闭包**：`xgc pack` 不收录仅被脚本字符串引用的 WAV → 整包 cooked 回放 PCM 全零 + 2 条 audio 读取失败；原生回放 PCM 6 段非零（均为 `bell.wav`；`tide.wav` 在启航帧触发但同帧切场景重置，PCM 为 0），世界/渲染/HUD 与 cooked 逐字节一致（证据 `T/edge/cooked/`、`evidence/cooked/`）。
  - **G2 编辑器**：XGC 版 `xgc-editor` 没有 `--headless` / `--ui-shot` / 截图参数，本任务未取得独立项目的编辑器实窗或编辑态截图。
  - **G3 严格 parity 内部线**未达（不抬线）；**G4 零分配 / XG-Bench** 未在本任务运行（由 m2 / m5 / 引擎回归负责）。
- **复跑**：`bash xgc/acceptance/m6-real/repro.sh`（纯 CPU，已实测 `repro-20261218-001329` 退出 0）；`--with-gpu` 追加旧/新截图对照，见 §9。
- **最终树复跑（2026-12-18 01:09）**：`TS=20261218-0109 bash xgc/acceptance/m6-real/repro.sh` 全步 exit 0（`tmp/xgc-m6-real/repro-20261218-0109/exit-codes.txt`，SHA-256 `f2637ea6…03b2b`）；用 01:08 重建的 debug `xgc.exe` 复核：`lua-api: legacy=182 registered=182 missing=0 standard_only=0 extra=0`、`check: scenes=2 entities=43 prefabs=1 scripts=3 assets=18 problems=0`，native==cooked 轨迹 cols1–4 一致。首次取证（23:48/00:13）使用 21:30 构建（M4 前，故 §3 A3 记录 `180/2/2`），该旧回执按原样保留；GPU 截图与严格 parity 结论仍取 23:52 批次，最终树未重拍。M4 收口后 Lua 审计已全绿，不改变 G1–G4 缺口。

## 1. §15.5 逐项验收（本任务视角）

| # | §15.5 要求 | 本任务结论 | 证据 / 说明 |
|---|---|---|---|
| 1 | P0 能力全 ✅、P1 差距有明确排期 | **不适用 / 依赖全局** | 能力状态与排期由 `xgc/STATUS.md`、`Docs/差距分析.md` 与 CUTOVER 门槛矩阵负责；本任务未重新评估 P0/P1。 |
| 2 | 3 个示例项目 + 1 个真实项目迁移后 `check` 0 问题、可玩、golden 通过 | **真实项目部分通过（有保留）**：`check` 0 问题 ✅、可玩 ✅、旧/新同机对照过 `gate` ✅；严格 parity 内部线未达（诊断）；3 个示例沿用 m6-samples / CUTOVER 494–508 证据，本任务**未重跑** | 迁移与 `check`：§3 A2–A5；可玩：§3 A9/A14；对照：§4；示例见 `tmp/xgc-m6-samples-next/` 与 CUTOVER。golden 口径：旧端同机渲染对比 + `xgc gate`；`xgc parity` 默认硬线未过如实列 G3。 |
| 3 | XG-Bench 中档预算全绿，且不劣于旧引擎同场景 | **不适用 / 未验证** | 由 m2（S1 静态城）与 m5（性能）负责；按 lead 要求本任务未运行任何 release 基准或 `m2-s1`/`m5-cpu` 基准。本任务只用 debug 构建做功能/回放/截图，不代表性能结论。 |
| 4 | 确定性 / 截图 / 零分配 / 回放四条门禁全绿 | **部分通过（有保留）** | 确定性 ✅（同机重复、跨时间复跑、旧/新重复 PNG、两次迁移产物、两次 pack 摘要逐字节一致）；截图：`gate` ✅ / 严格 `parity` 内部线 ❌（G3）；回放 ✅（旧/新状态与 PCM 对照、XGC 原生/整包四路轨迹前 4 列逐字节一致；cooked PCM 受 G1 影响）；**零分配**：本任务未跑（归引擎 `steady_state` / `hash_allocation` 回归与 CI）；示例三关的 37,255 步 golden 沿用 m2-course 记录，未重跑。 |
| 5 | 发布 / 回滚 / 迁移三条演练成功 | **通过** | 迁移：§3 A2–A5（`unmatched=0`，43 实体 1:1 映射）；发布：§6 冻结→v2 替换→回放（`ade6e94d…` / `8e7aad97…`）；回滚：§6 回滚冻结包→回放回 `84dad624…` / `ae1dbd92…`；另加中断恢复与 3 项篡改拒绝。插件授权 N/A（无原生插件，既有插件证据见 `examples/behaviors-plugin/README.md` 与 CUTOVER 693–699）。 |
| 6 | 文档（用户指南 / 参考 / 迁移指南）齐备 | **不适用 / 依赖文档任务** | 本任务交付两份中文 README（`real-project/README.md`、本文件）与 CUTOVER 建议文本（§8）；用户指南 / 参考 / 迁移指南的齐备性由文档任务与 lead 判定，不构成本任务单独结论。 |

**总体**：§15.5 第 2、5 条在「独立真实项目」维度上取得可复现闭环；第 4 条在确定性 / 回放 / `gate` 口径通过，但严格 parity、零分配与第 1/3/6 条仍需全局收口。**不宣称 §15.5 整体已通过。**

## 2. 环境、构建与时间窗

- 主机：Windows 10 / i7-10700 / 32 GB / RTX 2060，驱动 610.88，Vulkan；XGC 侧报告 `evidence/xgc-gpu/voyage-895-r1/gpu.txt`、旧端报告 `evidence/legacy-gpu/*.json` 的 `screenshot.adapter`。
- 二进制：`xgc/target/debug/{xgc,xgc-player,xgc-editor}.exe`（debug，非 release；未重编引擎，时间为 2026-12-17 21:18–21:30 产物）；旧端 `tmp/xgc-m6-samples-next/actual-7da5eba/legacy-build/target/debug/xgame-editor.exe`（旧仓库 `7da5eba` 构建，`build.exit.txt=0`；来源见 `tmp/xgc-m6-samples-next/README.md`）。
- **GPU 协调与时间**（lead 批准 23:45–00:05 独占窗口）：
  - 批次 1（`evidence/gpu-timeline.txt`）：23:51:55–23:51:59 旧端 4 次截图（harbor×2、lighthouse×2），23:52:28–23:52:33 XGC 整包/原生回放 2 次；串行，间隔处无其它 GPU 进程。
  - 批次 2（`evidence/edge/gpu-batch.log`）：23:59:52 批前只看到 `cargo`/`rustc`（m2-s1 的 CPU 阶段），无其它 GPU 进程；00:00:57–00:01:01 旧端 harbor-300/301 与 XGC harbor-300/301 串行；00:01:14–00:01:17 两次整包回放；均串行，单进程耗时 0–2 s。
  - 00:01:17 之后未再使用 GPU；00:09 的冻结/回滚演练与 00:13 的 `repro.sh` 均为 CPU；可能与 m2-s1 的 CPU 阶段并发，但不占 GPU。**未运行** `m2-s1` / `m5-cpu` 的 release 基准，未做高频 `nvidia-smi` 采样。
  - 说明：本任务只记录「本机 GPU 批次内没有其它 GPU 进程」，不声称对 m5 基准无影响；m5 基线已在 23:38:35 完成（lead 通知）。
- 写入范围：只写 `xgc/acceptance/real-project/**`、`xgc/acceptance/m6-real/**`、`tmp/xgc-m6-real/**`；未改引擎源码、旧仓库、`CUTOVER.md`、其它文档；未 `git commit/push`。旧端 `--check`/`--headless` 会在 `C:\Users\Administrator\AppData\Roaming\XGameEngine\logs\Editor.log` 写日志（仓库外，旧引擎行为）。

## 3. 验收矩阵（命令 → 实际结果 → 退出码 → 证据）

以下命令均在仓库根执行；`XGC=xgc/target/debug/xgc.exe`、`PLAYER=xgc/target/debug/xgc-player.exe`、`LEGACY=tmp/xgc-m6-samples-next/actual-7da5eba/legacy-build/target/debug/xgame-editor.exe`。`T=tmp/xgc-m6-real/20261217-2348`，`EV=xgc/acceptance/m6-real/evidence`。

| 编号 | 步骤 | 命令（关键参数） | 实际结果（摘要） | 退出码 | 证据 |
|---|---|---|---|---|---|
| A1 | 生成旧格式源 | `python xgc/acceptance/real-project/generate.py` | 重建 `LanternHarbor/`（40 文件）与 `inputs/`；确定性 GUID/几何/音频 | 0 | `real-project/LanternHarbor/`、`inputs/` |
| A2 | 旧端检查 | `$LEGACY --check xgc/acceptance/real-project/LanternHarbor` | `check: scenes=2 entities=43 lights=2 script_refs=4 audio_refs=0 material_refs=33 assets=18` / `OK (all referenced assets exist)` / `build scenes=2 order=[Scenes/harbor.ron, Scenes/lighthouse.ron]` | 0 | `real-project/migration/legacy-check.log`、`T/legacy-check.log` |
| A3 | 迁移 dry-run | `$XGC migrate --dry-run xgc/acceptance/real-project/LanternHarbor <新目录>` | `migrate: project=LanternHarbor scenes=2 entities=43 copied=36 prefabs=1 prefab_entities=2 components=261 asset_references=52 entity_references=19 unmatched=0`；`lua-api: legacy=182 registered=180 missing=2 standard_only=2 extra=0`（`error`,`warn`）；无写入 | 0 | `real-project/migration/migrate-dryrun.log`、`repro-*/logs/migrate-dry-run.log`（`dry-run wrote nothing: OK`） |
| A4 | 正式迁移 | `$XGC migrate xgc/acceptance/real-project/LanternHarbor $T/migrated/LanternHarbor` | 输出到新目录，旧源不动；2 场景、43 实体同号映射；产物 41 文件（+路径锁） | 0 | `T/migrate.log`、`real-project/migration/migrate.log`、`real-project/LanternHarbor-xgc/`、`entity-id-map.json` |
| A5 | XGC 检查 | `$XGC check $T/migrated/LanternHarbor` | `check: project=LanternHarbor scenes=2 entities=43 prefabs=1 scripts=3 assets=18 problems=0` / `check: OK` | 0 | `T/check.log`、`real-project/migration/check.log` |
| A6 | 旧端 harbor 第 300 帧（GPU） | `$LEGACY --headless --frames 300 --shot-size 1280x720 --screenshot $EV/legacy-gpu/harbor-300-r1.png --report $EV/legacy-gpu/harbor-300-r1.json --input-script xgc/acceptance/real-project/inputs/harbor-300.json xgc/acceptance/real-project/LanternHarbor`（共 2 次） | `ok=true frames=300`；相机 `mode=scene eye=[0,6.5,-10.5] target=[0.01643,6.02352,-9.62097]`；两次 PNG 逐字节一致 | 0 / 0 | `EV/legacy-gpu/harbor-300-r{1,2}.{png,json}`、`T/gpu-timeline.txt` |
| A7 | 旧端 lighthouse 第 350 帧（GPU） | 同上，用临时副本 `T/legacy-lighthouse-entry`（仅把 `entry_scene` 改为 `Scenes/lighthouse.ron`，旧端无 `--scene`），`--frames 350 --input-script inputs/lighthouse-350.json`，2 次 | `ok=true frames=350`；相机 `eye=[8,6,-12]`；两次 PNG 逐字节一致 | 0 / 0 | `EV/legacy-gpu/lighthouse-350-r{1,2}.{png,json}` |
| A8 | 旧端 harbor 第 301 帧（GPU，边界对齐） | 同 A6，`--frames 301 --input-script inputs/harbor-301.json` | `ok=true frames=301 input_events=8`；旧端 300 帧报告 `input_events=7`（第 301 帧的 `D up` 被丢） | 0 | `EV/edge/legacy-gpu/harbor-300.{png,json,log}`、`harbor-301.{png,json,log}` |
| A9 | XGC 整包 GPU 回放（2 次） | `$PLAYER $T/deliverable/package 895 --replay xgc/acceptance/real-project/inputs/voyage-895.input $T/cooked/voyage-895-r1 --capture 300,560,895`（r2 换输出目录） | 退出 0；`frames=895 entities=19 scripts=2 hash=ae1dbd92756eec12`；`frame-{300,560,895}.png/.hud.txt`、`gpu.txt`；r1=r2 逐字节一致 | 0 / 0 | `EV/cooked/voyage-895-r{1,2}/`、`T/edge/cooked/*.log`、`EV/edge/gpu-batch.log` |
| A10 | XGC 原生 GPU 回放（2 次） | `$PLAYER $T/migrated/LanternHarbor 895 --replay inputs/voyage-895.input $T/xgc-gpu/voyage-895-r1 --capture 300,560,895`（r2 换目录） | 退出 0；`hash=ae1dbd92756eec12`；PNG/HUD/trace 与 r1 逐字节一致，且 PNG/HUD 与 cooked 逐字节一致（`sha256sum` 对拍） | 0 / 0 | `EV/xgc-gpu/voyage-895-r{1,2}/`、`T/gpu-timeline.txt` |
| A11 | 单场景边界回放（GPU） | `$PLAYER $T/migrated/LanternHarbor 300 --replay inputs/harbor-300.input $EV/edge/xgc-gpu/harbor-300 --capture 300`；301 同理 | 300：`entities=18 hash=cdabbe52e2883404`；301：`hash=83ebe49ea2883404`（松键帧）；trace 第 300 行与 895 步回放第 300 行逐字节一致 | 0 / 0 | `EV/edge/xgc-gpu/harbor-{300,301}/`、`T/xgc-cpu-edge/` |
| A12 | 旧/新 300 帧对照 | `$XGC image-diff EV/legacy-gpu/harbor-300-r1.png EV/xgc-gpu/voyage-895-r1/frame-300.png`；`$XGC parity <旧> <新>`；301 同理 | 300：差异 2610/921600（0.28%）`mean_abs=0.02 max=143`；结构 749（0.0813%）过 gate（≤0.5% / ≤2%）；严格 parity 内部 175（0.0190%）→ 未通过（exit 1，诊断）。301：差异 2605（0.28%）`max=143`，结构 755（0.082%），内部 178（0.0193%）→ 未通过（诊断）；300 与 301 同为 0.28%，边界对齐全 | image-diff 0；parity 1 | `EV/diff/harbor-300.{diff,parity,analysis}.txt`、`EV/diff/analysis/`、`EV/edge/diff-301.txt`、`parity-301.txt` |
| A13 | 旧/新 lighthouse 对照 | `$XGC image-diff EV/legacy-gpu/lighthouse-350-r1.png EV/xgc-gpu/voyage-895-r1/frame-895.png`；`$XGC parity <旧> <新>` | 差异 3785/921600（0.41%）`mean_abs=0.01 max=138`；结构 325（0.0353%）= 轮廓 207 + 内部 118（0.0128%）；过 gate（≤0.5% / ≤2%）；严格 parity 内部 → 未通过（exit 1，诊断） | image-diff 0；parity 1 | `EV/diff/lighthouse-895.{diff,parity,analysis}.txt`、`EV/diff/analysis/` |
| A14 | 旧端 CPU 回放（无 GPU） | `$LEGACY --headless --frames 300 --input-script inputs/harbor-300.json --report ... --dump-scene ... xgc/acceptance/real-project/LanternHarbor`；301、lighthouse-350 同理 | harbor-300 `ok=true bodies=3 colliders=3 input_events=7 audio={active:3,available:false,cached_clips:1,failed_clips:0}`；harbor-301 `input_events=8`；lighthouse-350 `bodies=1 colliders=1 input_events=12`；旧端 `--headless` 音频设备不可用（`available:false`） | 0 | `T/legacy-cpu/`、`EV/edge/legacy-cpu/`、`T/legacy-gpu/*.json`（含 CPU 字段） |
| A15 | XGC CPU 回放（原生 / 整包） | `$PLAYER $T/migrated/LanternHarbor 895 --replay inputs/voyage-895.input $T/xgc-replay-cpu`；`$PLAYER $T/deliverable/package 895 --replay inputs/voyage-895.input <out>` | 均退出 0，`hash=ae1dbd92756eec12`；原生 CPU trace `7e0f9409…` == GPU trace；整包 CPU trace `f7228764…` == GPU trace；原生 vs 整包 trace 前 4 列（步号/场景代际/场景/实体数）全 895 行相同、世界哈希一致 | 0 / 0 | `T/xgc-replay-cpu/trace.txt`、`T/edge/cooked/`、`T/cooked/`、`EV/cooked/` |
| A16 | 组包 / 冻结 | `$XGC check $T/drill/source-v1`；`$XGC pack $T/drill/source-v1 $T/drill/release/package`；独立副本 → `frozen/package` | `pack: 35 个文件（含 2 个 XGCB 世界）`；包清单 36 文件（含 `cook.json`）摘要 `84dad624…`；包内无 Audio（见 G1） | 0 / 0 | `EV/drill/freeze-v1.{manifest.json,sha256}`、`EV/drill/logs/01,02-*.log` |
| A17 | 冻结 / 发布 / 回滚 / 恢复 / 篡改演练 | `python xgc/acceptance/m6-real/publish_rollback_drill.py --xgc $XGC --player $PLAYER --migrated $T/migrated/LanternHarbor --inputs xgc/acceptance/real-project/inputs --work $T/drill` | 13 步、16 条断言全 PASS（`all_assertions_pass=true`）；详见 §6 | 0（总） | `EV/drill/drill-summary.json`、`EV/drill/logs/01–13-*.log`、`EV/drill/*.{manifest.json,sha256}`、`T/drill/` |
| A18 | 跨时间复跑 | `bash xgc/acceptance/m6-real/repro.sh` → `repro-20261218-001329` | 生成→旧检→dry-run→迁移→check→原生回放→pack→整包回放→drill 全 exit 0；`trace-cols1-4.diff` 为空（0 行）；迁移树 41 文件 SHA 与首轮全同、freeze/v2 包摘要与首轮全同、native trace 与首轮全同 | 0 | `tmp/xgc-m6-real/repro-20261218-001329/`（`exit-codes.txt`、`logs/`、`migrated/`、`replay-native/`、`replay-cooked/`、`trace-cols1-4.diff`、`drill/`） |
| A19 | 编辑器（无头 / `--ui-shot` / 实窗） | `xgc/target/debug/xgc-editor.exe --help`；源码 `crates/xgc-editor/src/main.rs` | `--help` → stderr `未知或多余的参数：--help` + `用法：xgc-editor [项目目录 | project.xgc | 世界.json] [--trust-native-plugin <DLL SHA-256>:<描述 SHA-256>]…`，退出码 2；XGC 编辑器**无** `--headless` / `--ui-shot` / `--screenshot` 参数，现有截图测试均为特定样例/夹具的环境变量钩子，无通用项目编辑态截图入口 → **未取得**独立项目编辑器证据（未启动实窗，避免窗口/GPU 占用） | 2 | 缺口 G2；见 `crates/xgc-editor/src/main.rs`、`src/app/hierarchy_tests.rs:211`、`src/app/native_play.rs:371` |
| A20 | 插件授权 / 篡改拒绝（原生插件） | — | 本项目无原生插件（`Plugins/` 不存在）→ SHA-256 授权、错误摘要拒绝、插件 DLL/描述篡改拒绝 **不适用**；既有插件授权与拒绝证据见 `examples/behaviors-plugin/README.md` 与 CUTOVER 693–699，未在本项目重跑 | N/A | `real-project/README.md`「边界」 |

> 所有「通过」项均以退出码 0 + 原始日志/JSON/PNG 为准；`parity` 的两条 exit 1 是严格诊断的**如实失败**，不作为通过项；`A17` 演练中按设计有 4 个非零退出（坏源 pack 1、篡改回放 1×2、缺资产 check 2），由断言核对。

## 4. 旧 / 新画面对照（同机、同分辨率、同取景）

**方法**：相同 RTX 2060 / Vulkan / 610.88、1280×720、旧端 `mode=scene` 自动取景；旧端 `--headless --frames N --shot-size 1280x720 --screenshot ... --input-script ...`，XGC 用 895 步同源输入回放在 `--capture 300,560,895` 取帧。harbor 对旧 300 帧 ↔ XGC 第 300 帧；lighthouse 对旧 350 帧 ↔ XGC 第 895 帧（= 灯塔段第 351 步；`S` 274–308 后船静止，旧 350 帧为其前 1 个静止步）。旧端无 `--scene`，灯塔走临时副本改 `entry_scene`。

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

**HUD 文案同步核对**（`--capture` 导出 `*.hud.txt`，原生与 cooked 逐字节一致）：第 300 步 `Title="LANTERN HARBOR"`、`Score="Lanterns 3/3  Cargo 0/2"`、`Hint="Return to the dock and press E"`、`Button="Cast Off"`；第 560 步 `Title="LIGHTHOUSE POINT"`、`Score="Lanterns 0/2  Beacon dark"`；第 895 步 `Title="LIGHTHOUSE POINT"`、`Score="Lanterns 2/2  Beacon lit"`、`Hint="Voyage complete. The harbor is safe tonight."`。Lua 日志：`Harbor: voyage started` → `collected lantern 1/3..3/3` → `cast off to the lighthouse` → `Lighthouse: arrived at the point` → `collected lantern 1/2..2/2` → `Lighthouse: beacon lit! voyage complete`。

## 5. 回放、确定性与音频闭包（G1）

**四路回放（原生 CPU / 原生 GPU / 整包 CPU / 整包 GPU，895 步）**：

| 入口 | 终态 | 世界哈希 | trace SHA-256 | 与 golden 关系 |
|---|---|---|---|---|
| 原生 GPU（r1=r2） | `frames=895 entities=19 scripts=2` | `ae1dbd92756eec12` | `7e0f94097acbe9750bc9560c54e09c72da5e34d7ef1f842f14ad4d7cdd933b39` | 基线（`EV/xgc-gpu/voyage-895-r1/trace.txt`） |
| 原生 CPU | 同上 | `ae1dbd92756eec12` | `7e0f9409…`（与 GPU 逐字节相同） | `T/xgc-replay-cpu/trace.txt` |
| 整包 GPU（r1=r2） | 同上 | `ae1dbd92756eec12` | `f7228764e4b5d09a6768cc2637746e835257ab23d1c02ab3782724e75c0cdb78` | 与原生仅 PCM 列不同 |
| 整包 CPU | 同上 | `ae1dbd92756eec12` | `f7228764…` | `T/edge/cooked/`、`EV/cooked/` |

- **前 4 列逐字节一致**：原生 vs 整包 trace 的 895 行中，步号 / 场景代际 / 场景路径 / 实体数完全相同（`diff` 为空）；世界哈希（第 5 列）相同；PNG、HUD、`gpu.txt` 相同。**唯一差异**是 PCM 采样列：整包 PCM 全零。`repro.sh` 独立复跑得到相同的 trace（native `7e0f9409…`、cooked `f7228764…`）。
- **重复与跨时间确定性**：XGC GPU r1=r2（trace、3 张 PNG、3 份 HUD、`gpu.txt` 逐字节相同）；旧端 r1=r2 PNG 逐字节相同；两次迁移产物 41 文件逐文件 SHA 相同（树摘要 `5ba23d291cf65073077762910e6b78ad5a549f4fadb249fcde4d9b2a768eade6`）；两次 `pack` 的冻结包摘要相同、v2 包摘要相同；`repro-20261218-001329` 与首轮一致（§3 A18）。
- **音频触发映射（原生 vs cooked）**：`trace.txt` 的 PCM 非零区间为 35–82、153–200、278–325（港湾拾灯 3 次，`harbor.lua:74` `bell.wav` 0.8/1.0，各 48 步）、615–658、735–778（灯塔岬拾灯 2 次，`lighthouse.lua:73` `bell.wav` 0.8/1.1，各 44 步）、875–895（点亮信标，`lighthouse.lua:95` `bell.wav` 0.9/0.75，被 895 步截断为 21 步），与实体数下降帧 35/153/278/615/735/875 一一对应；`harbor.lua:93` 在启航帧（545）先 `play_sound(tide.wav,0.7,0.8)` 再 `harbor.lua:95 load_scene`，场景切换会重置音频（`xgc/crates/xgc-host/tests/scene_switch.rs:90` 断言切换后 `audio_samples` 全零），因此原生 trace 第 545 步 PCM=0、`tide.wav` 采样未出现；cooked 日志在 `Harbor: cast off to the lighthouse` 之后打印 `audio: 读取 Resources/Audio/tide.wav 失败`，证明 tide 触发与读取请求确实发生。原生日志无 audio 错误；cooked 日志有 `bell.wav`（首次拾灯）与 `tide.wav` 两条读取失败。
- **旧/新状态一致**：旧端 harbor-300 `--dump-scene` 的 `Boat` 位置为 `(3.3833337, 0.35, -0.08333339)`，与输入解析值 `bx=3.3833333, bz=-0.0833333` 相符（Y 恒 0.35 为水面航行高度）；旧端 dump 中 `Crate.A/B` 位于 `(-6.6, 0.7, 2.75)` / `(-4.6, 0.7, 2.85)`（与场景摆放一致、物理静止）。XGC 侧不导出逐实体位置（trace 只含场景代际/实体数/哈希/PCM），位置与视觉一致性由旧端 dump、Lua 路标、HUD 文本、画面差异（§4）与 300/301 边界对照综合核对。旧端 300 帧与 301 帧 `input_events=7/8` 的边界已复验（§4）。旧端 CPU 的 `audio.available=false` 是旧端无音频设备，`cached_clips=1` 只加载到 1 个 clip；新端原生回放 6 段非零 PCM 均为 `bell.wav`（港湾拾灯 3 次 + 灯塔岬拾灯 2 次 + 点亮信标 1 次），音频触发映射见上条（`T/xgc-gpu`、`T/edge/cooked` 对照）。旧端 dump 的静态场景哈希不可跨引擎直接比，本任务以画面、位置、HUD、事件与轨迹列对表为准。

**G1：cooked 音频闭包缺口（工具链真实缺口，未修）**

- 现象：原生回放 6 段非零 PCM（第 35–82、153–200、278–325、615–658、735–778、875–895 步，每步 800 样本，均为 `bell.wav`；`tide.wav` 在启航帧触发但同帧切场景重置，见上条）；整包回放 PCM 全零，stderr/日志多出 2 条：`audio: 读取 Resources/Audio/bell.wav 失败：文件不存在：Resources/Audio/bell.wav`、`audio: 读取 Resources/Audio/tide.wav 失败：文件不存在：Resources/Audio/tide.wav`（失败缓存后不再重试）。`pack` 输出 35 个内容文件，包清单无 `Resources/Audio/`。
- 根因：`xgc pack` 的依赖闭包从组件 schema 的资产引用（及预制体/材质/glTF 外链）出发；`LanternHarbor` 的 2 个 WAV 只出现在 Lua 的 `play_sound("Resources/Audio/…")` 字符串里，不被扫描。旧端检查也显示 `audio_refs=0`（旧端同样没有声明式音频资产引用）；但旧端运行时从项目目录直接读，XGC 整包只带闭包文件，因此新引擎整包暴露此缺口。对照 CUTOVER 669「模型、脚本和音频按项目根与 `search_paths` 的顺序解析，组包保留实际命中的位置」——对**组件引用**的音频成立，对**脚本字符串**引用的音频不成立；建议后续在 `cook` 依赖扫描中补脚本字符串/显式音频清单，或提供项目级 `audio` 资产清单。按 lead 00:04 指示，不修改引擎、不换成「组件引用版重跑」掩盖；本项目按真实独立项目收口。
- 影响：整包内无背景/事件音（PCM 全零、2 条 audio 读取错误日志）；不影响世界状态、渲染、HUD、场景切换与退出码（仍为 0）。最小复现：`$XGC pack <migrated> <out>` → `ls <out>/Resources/Audio` 不存在；`$PLAYER <out> 895 --replay inputs/voyage-895.input <out2>` → 日志 2 条 audio 失败，trace PCM 列全 0；`$PLAYER <migrated> 895 --replay …` → 6 段非零。证据：`T/edge/cooked/voyage-895-{r1,r2}.log`（r1 上文）、`T/edge/cooked/*/trace.txt`、`T/xgc-gpu/voyage-895-r1/trace.txt`、`EV/drill/freeze-v1.manifest.json`（无 Audio 文件）。

## 6. 冻结 / 发布 / 回滚 / 篡改拒绝演练

**工具链事实**（命令真相源：`xgc/crates/xgc-cli/src/main.rs`、`xgc/crates/xgc-asset/src/cook/publish.rs`、`xgc-host/src/cooked.rs`）：

- XGC CLI **没有** `build` / `publish` / `rollback` / `freeze` 子命令；「发布」= `xgc pack`（整项目 → 输出目录，含 XGCB 世界、`cook.json` 清单与文件表），「回滚」= 用上一版包替换当前输出目录；`xgc run-cooked` / `xgc-player <包>` 读取并逐字节校验包内文件。
- `pack` 的发布事务：在输出父目录持 `.xgc-pack.lock`；先把旧输出改名为同级 `.xgc-pack-previous-<输出名>`（并在旧输出内放空标记目录 `.xgc-pack-transaction`），暂存目录完成后换上；成功则回收 previous；失败保留上一版；启动时 `recover_locked` 处理「output 缺失 + previous 存在」的已中断状态（校验后换回）。因此「冻结」按 `check` → `pack` 到新目录 → 独立冻结副本 + manifest/SHA-256 实施；**v1 冻结副本与 v2 发布包并存**构成一个版本周期，回滚即用冻结副本替换当前包。
- 本演练未单独使用 `xgc cook` / `xgc run-cooked`：`pack` 内部走同一套 `cook` 管线，回放用 `xgc-player <包>` 覆盖 cooked 入口。

**演练步骤（`publish_rollback_drill.py`，`T/drill`，00:09:02–00:09:06，CPU）**：

| # | 步骤 | 命令 | 退出码 | 结果与断言 |
|---|---|---|---|---|
| 1 | `freeze-check-v1` | `$XGC check drill/source-v1` | 0 | `problems=0` / `check: OK` |
| 2 | `freeze-pack-v1` | `$XGC pack drill/source-v1 drill/release/package` | 0 | `pack: 35 个文件（含 2 个 XGCB 世界）`；清单 36 文件、摘要 `84dad624c882f3209a6a33118125ccdbf320fc0e967c68ee2931acd33742e911`；复制到 `frozen/package` |
| 3 | `replay-v1` | `$PLAYER drill/frozen/package 895 --replay inputs/voyage-895.input drill/replays/v1-frozen` | 0 | `hash=ae1dbd92756eec12`；trace `f7228764…`；末行 `895 1 "Scenes/lighthouse.ron" 19 ae1dbd92756eec12 800 0 14d5bceae7b5b1a5` |
| 4 | `pack-v2-candidate` | 复制 `source-v1` → `source-v2`（改 `Scripts/lighthouse.lua` 两处完成文案追加 ` [v2]`）；`$XGC pack drill/source-v2 drill/candidate-v2/package` | 0 | 候选包摘要 `ade6e94d0b9b11ec10bcaf9fe30ba5971d36041af6a3b496fcdc5199521b42f1` |
| 5 | `replay-v2-candidate` | `$PLAYER drill/candidate-v2/package 895 --replay … drill/replays/v2-candidate` | 0 | `hash=8e7aad9759e1b36a`；日志含 `Lighthouse: beacon lit! voyage complete [v2]`；HUD 含 `[v2]` |
| 6 | `release-v2-replace` | `$XGC pack drill/source-v2 drill/release/package`（输出已存在） | 0 | 成功替换；事后 `exists=true, marked=false, previous_exists=false, lock_exists=true`（旧包回收、无 marker/previous 残留）；摘要 `ade6e94d…` == 候选 |
| 7 | `replay-v2-released` | `$PLAYER drill/release/package 895 --replay … drill/replays/v2-released` | 0 | `hash=8e7aad9759e1b36a`，v2 文案可见 |
| 8 | `replay-v1-rollback` | 用 `frozen/package` 替换 `drill/release/package`；`$PLAYER drill/release/package 895 --replay … drill/replays/v1-rollback` | 0 | 包摘要 == 冻结 `84dad624…`；`hash=ae1dbd92756eec12`；无 `[v2]`；trace == 冻结回放 `f7228764…` |
| 9 | `recovery-broken-pack` | 模拟中断：`release/package` → `release/.xgc-pack-previous-package` 并置 `.xgc-pack-transaction` 标记；`$XGC pack drill/source-broken drill/release/package`（`source-broken` = `source-v1` 删 `Resources/Models/boat.glb`） | 1（预期） | 失败日志：`烹饪失败：场景 Scenes/harbor.ron：实体 6 render.mesh.model guid://afa01e6052b23147b115628df99da8b3：… 对应的文件不存在：…\source-broken\Resources\Models\boat.glb`；事后 `exists=true, marked=false, previous_exists=false`，摘要 == 冻结 `84dad624…`（自动恢复上一版） |
| 10 | `replay-v1-recovered` | `$PLAYER drill/release/package 895 --replay … drill/replays/v1-recovered` | 0 | `hash=ae1dbd92756eec12`；trace `f7228764…`（恢复出的 v1 可运行） |
| 11 | `tamper-script-replay` | 包副本 `Scripts/bob.lua` 追加 `-- tampered by m6-real drill`；`$PLAYER <tampered> 895 --replay …` | 1（预期） | `cooked 文件校验失败：文件内容变化：Scripts/bob.lua`；未执行 |
| 12 | `tamper-world-replay` | 包副本 `Worlds/scenes/harbor.xgcb` 末尾追加 `\x00tampered`；`$PLAYER <tampered> 895 --replay …` | 1（预期） | `cooked 文件校验失败：文件内容变化：Worlds/scenes/harbor.xgcb` |
| 13 | `tamper-project-check` | 项目副本删 `Resources/Models/lantern.glb`；`$XGC check <tampered>` | 2（预期） | `check: project=LanternHarbor scenes=2 entities=43 prefabs=1 scripts=3 assets=18 problems=6`；6 条 `[asset.missing]`（harbor 实体 9/10/11、lighthouse 实体 27/36/37，`guid://fb27716111e6eb334f4f9bc5551de430` 对应 `Resources/Models/lantern.glb` 不存在） |

`drill-summary.json`：13 步；16 条断言全 `true`（`freeze_*`、`candidate_*`、`release_v2_*`、`rollback_*`、`recovery_*`、`tamper_*`）；`all_assertions_pass=true`。首轮演练的 2 次失败（`T/drill-attempt1`：回放输出父目录不存在；`T/drill-attempt2-wrong-frames`：篡改用例误传 60/20 帧被 player 以「无头帧数须与回放的 895 步相等」拒绝，非真实篡改拒绝）保留未删，有效结果在 `T/drill`。

**与 §15.6 回滚四条对照**：

| §15.6 要求 | 本次证据 / 说明 |
|---|---|
| 旧仓库 tag 永久保留，可随时构建旧引擎 | 旧仓库 tag/历史不在本任务写入范围；旧端二进制由 `7da5eba` 构建（`tmp/xgc-m6-samples-next/actual-7da5eba/legacy-build/`，`build.exit.txt=0`），本任务未重建旧引擎。 |
| 迁移输出到新目录，旧项目不动 | `migrate` 只读 `xgc/acceptance/real-project/LanternHarbor`，产物写到 `tmp/.../migrated/LanternHarbor`；跨时间复跑生成同源树、迁移树 41 文件逐文件一致（源未被迁移改写；`generate.py` 重建的是同一字节内容）。 |
| 新引擎发布包与旧包并存一个版本周期 | 冻结副本 `drill/frozen/package`（v1）与 `drill/release/package`（v2）并存；回滚即用冻结 v1 覆盖发布位。**未做**「旧引擎产物包」与 XGC 包的同位并存/切换（旧引擎 `--build` 产物布局与 XGC 包不同，CUTOVER 未要求旧包格式共存，此项按「上一稳定版本 = 冻结的 XGC v1 包」实施）。 |
| 回滚演练写进 M6 出口，不靠「应该能回」 | 本文件 §6 + `publish_rollback_drill.py` + `evidence/drill/`（13 步、16 断言、摘要/回放/日志）；回滚后回放 trace 与冻结回放逐字节相同。 |

**插件显式 SHA-256 授权 / 篡改拒绝**：`LanternHarbor` 无原生插件（无 `Plugins/`、`project.xgc` 无原生插件声明），不适用 `--trust-native-plugin` 与 `xgc pack` 的插件门禁；包内脚本/世界篡改与项目缺资产已按上表演练。原生插件授权的既有证据（BehaviorsDemo，DLL/描述双 SHA-256、错误摘要与篡改均退出 1，重打包退出 2）见 `examples/behaviors-plugin/README.md` 与 CUTOVER 693–699，本任务未重复执行。

## 7. 缺口、最小复现与未完成项

| 编号 | 缺口 | 最小复现 / 证据 | 影响 | 处置 |
|---|---|---|---|---|
| G1 | `pack` 不收录脚本字符串引用的 WAV | 见 §5 G1 | 整包无事件音（PCM 全零 + 2 条 audio 读取失败）；世界/渲染/HUD 不变 | 未修；按 lead 00:04 指示保留真实项目证据，建议后续补脚本字符串/显式音频清单扫描 |
| G2 | XGC 编辑器无 `--headless` / `--ui-shot` / 截图参数；无通用项目编辑态截图入口 | `xgc-editor.exe --help`；`crates/xgc-editor/src/main.rs` 仅解析项目路径与 `--trust-native-plugin`；现有截图测试（`hierarchy_tests.rs:211`、`native_play.rs:371`、`project_plugins.rs:124`）绑定特定样例/夹具 | 独立项目的「编辑器无头 / `--ui-shot` / 编辑态」验收项**未通过（无证据）**；未用旧端 `--ui-shot` 冒充 XGC 编辑器 | 如实列缺口；建议在 XGC 编辑器加只读 `--ui-shot`/`--headless`（或通用环境变量钩子）后补测 |
| G3 | 严格 parity 内部线未达 | `xgc parity <old> <new>` → exit 1；内部 175（0.0190%）/ 118（0.0128%）> 0.01% | 严格视觉对等诊断不通过；`gate` 端到端口径通过；差异为 HUD 文字边与动态物/阴影 1–2 px 带 | 不抬线；§4 归因；待渲染侧评估 MSAA/软阴影差异是否需进一步对齐 |
| G4 | 零分配 / XG-Bench 中档预算未在本任务运行 | — | §15.5 第 3、4 条（零分配 / bench 部分）不由本任务证明 | 依赖 m2 / m5 / 引擎回归与 CI 记录；本任务未跑任何 release 基准 |
| G5 | 旧端无 `--scene`，lighthouse 对照用临时改 `entry_scene` 的副本 | `T/legacy-lighthouse-entry/`；XGC 取 895 步中的灯塔段（相对第 351 步，船静止） | 对照存在 1 个静止步差；旧/新构图与 HUD 一致，差异 0.41% | 方法已记录，不冒充同帧；旧端源码未改 |
| G6 | 无原生插件、无 `--plugin-map` | 项目无 `Plugins/` | 插件授权/映射不在本项目范围 | 引用既有 `examples/behaviors-plugin` 证据；`--plugin-map` 不适用 |
| G7 | `repro.sh --with-gpu` 整条路径未端到端复跑 | 默认 CPU 路径已实测（`repro-20261218-001329`）；GPU 步骤在窗口中逐条手工执行 | 复跑脚本 GPU 分支按相同命令拼装，未作为单次调用验证 | 已在 `repro.sh` 注释标明依赖旧端二进制与独占 GPU；窗口内未再占用 GPU |
| G8 | 旧端 `--check`/`--headless` 写仓库外 `%APPDATA%\XGameEngine\logs\Editor.log` | 旧引擎行为 | 不影响仓库状态；复跑会写用户目录日志 | 如实记录；未改旧端 |

**明确未做**：未改引擎源码 / 未改 `CUTOVER.md` / 未改现有文档；未 `git commit/push`；未跑 release 基准与零分配测试；未做旧引擎产物包与 XGC 包的同位切换；未取得编辑器实窗或 `--ui-shot` 截图；未做原生插件授权（项目无插件）；未重跑 3 个示例项目与 m2-course（沿用既有证据）。

## 8. 与 CUTOVER 的差异、建议更新文本

**与现有 CUTOVER 的关系**：

- CUTOVER 494–508 记录三个独立迁移样例（showcase / character / components），并声明「独立真实项目、完整迁移和冻结、发布及回滚演练仍待验收」。本次为该声明补上独立真实项目 + 迁移 + 冻结 + 发布 + 回滚 + 恢复 + 篡改拒绝的真实闭环；**未改动** CUTOVER 正文。
- CUTOVER 653–708 已记录 `pack` 依赖、发布事务（previous/marker/lock）、整包回放与插件包；本次在同一套 debug 二进制上独立复验了事务替换、中断恢复（output 缺失 + previous + marker）、坏源失败保上一版、包文件篡改拒绝与项目缺资产 `check` 退出 2；未发现与 CUTOVER 机制描述矛盾之处，`drill` 结果可作补充证据。
- **CUTOVER 669 的表述需限定**：「模型、脚本和音频按项目根与 `search_paths` 的顺序解析，组包保留实际命中的位置」——本次实测音频只有被**组件 schema 引用**时才入包；仅脚本字符串 `play_sound("Resources/Audio/…")` 引用的 WAV 不入包（G1）。建议在该段补一句限定，或后续修复依赖扫描（补脚本字符串/显式音频清单）。
- **CUTOVER 625 / 视觉对等**：CUTOVER 现有编辑器截图证据均针对 XGame/特定夹具；XGC 编辑器没有通用项目截图入口（G2）。本次独立项目严格 `parity` 内部线未达（G3），与 CUTOVER 中「动态帧由 `gate` 守、严格线在状态对齐帧」的口径一致；建议在 CUTOVER 明记真实项目的 `gate` 通过 + 严格内部线诊断结果。
- 本次未重跑 `m2-s1` / `m5` 基准，不改变 CUTOVER 的 S1/性能数字；未重跑三关（m2-course）与三个阶段样例，其记录保持原样。
- 本次未改 `xgc/acceptance/README.md`（范围外）；建议 lead 在索引里加一行指向 `m6-real/README.md` 与 `real-project/README.md`。

**建议 CUTOVER 更新文本（可直接粘贴，替换第 508 行末句并新增小节）**：

替换第 508 行末句：

> 第一轮三个项目的输入、轨迹、图片和校验记录位于验收机 `tmp/xgc-m6-samples-next/`。上表只记录各样例已测入口，不等同于 §15.5 已通过。独立真实项目 LanternHarbor 的迁移、冻结、发布与回滚演练见[独立真实项目 LanternHarbor](#独立真实项目-lanternharbor)；其编辑器实窗截图、cooked 脚本音频闭包与严格 parity 内部线仍开放。

在「三个独立迁移样例」之后新增小节：

```markdown
## 独立真实项目 LanternHarbor

[LanternHarbor](acceptance/real-project/README.md)（灯港夜航）是为 M6 从零创作的独立项目：2 个场景、43 个实体（harbor 21 / lighthouse 22）、1 个预制体、3 份 Lua、3 个自写 GLB、9 个材质、2 段合成 WAV；不是从 XGame 或既有样例复制。旧格式源由 `acceptance/real-project/generate.py` 确定性生成，迁移输出到新目录后旧源未改：旧端 `--check` 退出 0（`scenes=2 entities=43 lights=2 … assets=18`），`migrate --dry-run` 与正式迁移退出 0（`copied=36 prefabs=1 prefab_entities=2 components=261 asset_references=52 entity_references=19 unmatched=0`；Lua API 缺 2 个均为标准库 `error`/`warn`），`xgc check` 退出 0（`problems=0`）。回执、`entity-id-map.json` 与迁移后项目副本位于 `acceptance/real-project/`。

玩法与回放：895 步输入（WASD + E）完成两场景，第 545 步启航切入灯塔场景，终态 19 实体 / 2 脚本 / 哈希 `ae1dbd92756eec12`。XGC 原生 CPU、原生 GPU、整包 CPU、整包 GPU 四路轨迹的前 4 列（步号/场景代际/场景/实体数）与终态哈希逐字节一致，PNG/HUD 逐字节一致；重复运行与跨时间复跑（`tmp/xgc-m6-real/repro-20261218-001329/`）逐字节一致。原生回放 PCM 在 6 段非零（均为 `bell.wav`；`tide.wav` 启航帧触发但同帧切场景重置，PCM 为 0）；整包 `pack`（35 个内容文件 + `cook.json`，摘要 `84dad624…`）因只按组件 schema 依赖扫描、不收录脚本字符串引用的 WAV，cooked 回放有 2 条 audio 读取失败且 PCM 全零——已记录的工具链缺口，世界/渲染/HUD 不受影响。

同机旧/新画面（RTX 2060 / Vulkan / 610.88，1280×720，旧端 `mode=scene`）：harbor 第 300 帧总差异 2610/921600（0.28%）、结构性 749（0.0813%）、`max=143`，过 `xgc gate`（结构 ≤0.5%、总差异 ≤2%）；lighthouse 第 895 帧对旧端 350 帧总差异 3785/921600（0.41%）、结构性 325（0.0353%）、`max=138`，过 `gate`。`xgc parity` 严格内部线（≤0.01%）未达：harbor 内部 175（0.0190%）、lighthouse 118（0.0128%），差异集中在 HUD 文字抗锯齿边与箱子/码头/水面边缘的 1–2 像素带与软阴影，无大片或几何级差异；未调阈值。旧端无 `--scene`，灯塔对照用临时副本改 `entry_scene` 跑 350 帧，XGC 取 895 步中的灯塔段（相对第 351 步，`S` 274–308 后船静止）。证据：`acceptance/m6-real/evidence/`。

发布、冻结与回滚演练（`acceptance/m6-real/publish_rollback_drill.py`，13 步、16 条断言全过）：冻结前 `check` 退出 0 → `pack` 退出 0（包清单 36 文件，摘要 `84dad624…`）并保留独立冻结副本 → 冻结包 CPU 回放（`ae1dbd92…`）→ 候选 v2（仅改灯塔完成文案与 HUD）`pack` 退出 0（`ade6e94d…`）→ 替换发布 v2（旧包按事务回收，无 marker/previous 残留；回放 `8e7aad9759e1b36a`）→ 用冻结包回滚 v1（摘要与回放回到 `84dad624…` / `ae1dbd92…`）→ 模拟中断（output 缺失 + previous + 事务标记）后坏源打包退出 1 并自动恢复上一版，回放通过 → 篡改包内脚本/世界分别被播放器以退出 1 拒绝（`cooked 文件校验失败：文件内容变化：…`），删模型后 `check` 退出 2（6 条 `[asset.missing]`）。项目无原生插件，插件 SHA-256 授权不适用；既有插件证据见 `examples/behaviors-plugin/README.md`。

未完成项：独立项目的编辑器无头 / `--ui-shot` / 实窗截图（XGC 编辑器无此参数，未以旧端 `--ui-shot` 代替）；cooked 脚本音频闭包（G1）；严格 parity 内部线；零分配与 XG-Bench 由引擎回归 / m2 / m5 负责，本次未跑基准。详细验收矩阵、哈希与复跑说明见 [`acceptance/m6-real/README.md`](acceptance/m6-real/README.md)。
```

**给 `xgc/acceptance/README.md` 的索引建议**（范围外，未改）：新增一行——`M6 独立真实项目与发布回滚演练见 [m6-real/README.md](m6-real/README.md)，旧格式项目源见 [real-project/README.md](real-project/README.md)。`

## 9. 可复跑与证据索引

### 复跑

```sh
# 纯 CPU（约 30 s；生成→旧检→dry-run→迁移→check→原生回放→pack→整包回放→drill）
# 输出 tmp/xgc-m6-real/repro-<时间戳>/；已存在则拒绝；不覆盖历史回执。
bash xgc/acceptance/m6-real/repro.sh

# 追加 GPU 分支（旧/新截图 + image-diff + parity + 整包 GPU 回放）：需独占 GPU 与旧端二进制
bash xgc/acceptance/m6-real/repro.sh --with-gpu

# 单独跑冻结/发布/回滚/篡改演练（输出目录必须不存在）
python xgc/acceptance/m6-real/publish_rollback_drill.py \
  --migrated tmp/xgc-m6-real/20261217-2348/migrated/LanternHarbor \
  --inputs xgc/acceptance/real-project/inputs \
  --work tmp/xgc-m6-real/<新时间戳>/drill

# 差异归因（只读 PNG，写 --out 目录；需 Pillow，可用 load_workspace_dependencies 的 Python）
python xgc/acceptance/m6-real/analyze_diff.py \
  --old ev/legacy-gpu/harbor-300-r1.png --new ev/xgc-gpu/voyage-895-r1/frame-300.png \
  --out tmp/xgc-m6-real/<新时间戳>/diff-analysis --name harbor-300
```

- 旧端二进制默认路径 `tmp/xgc-m6-samples-next/actual-7da5eba/legacy-build/target/debug/xgame-editor.exe`（可用 `LEGACY_EDITOR=…` 覆盖；缺失时 `repro.sh` 打印 SKIP 旧端步骤，仍完成 XGC 侧闭环）。
- 环境变量：`XGC`、`PLAYER`、`LEGACY_EDITOR`、`TS`、`OUT`（见 `repro.sh` 头部）。
- `repro.sh` 已实测记录：`tmp/xgc-m6-real/repro-20261218-001329/exit-codes.txt`（11 行全 `exit=0`）、`logs/`、`migrated/`、`replay-native/`、`replay-cooked/`、`trace-cols1-4.diff`（0 行）、`deliverable/package/`、`drill/`。它只写 `tmp/xgc-m6-real/repro-<TS>/`，并确定性重建 `xgc/acceptance/real-project/{LanternHarbor,inputs}`（README 位于上一级，不会被清）。
- 覆盖说明：`repro.sh` 的默认 CPU 分支**不**包含 GPU 截图/diff（`--with-gpu` 才追加）；本报告 §3–§6 的 GPU 与演练结果来自 2026-12-17 23:48–00:13 的原始运行，证据已固化在 `evidence/`。`drill` 脚本不覆盖已存在 `--work`；`repro.sh` 不覆盖已存在时间戳目录。

### 证据索引

- 固化证据（随仓库）：`xgc/acceptance/m6-real/evidence/`
  - `legacy-gpu/`：旧端 harbor-300 与 lighthouse-350 各 2 次 PNG+JSON（r1=r2）。
  - `xgc-gpu/voyage-895-r{1,2}/`：XGC 原生 GPU 回放（3 PNG + 3 HUD + trace + gpu.txt）。
  - `cooked/voyage-895-r{1,2}/`：XGC 整包 GPU 回放（同上；PNG/HUD 与原生同，trace PCM 为 0）。
  - `diff/`：`harbor-300`、`lighthouse-895` 的 `.diff.txt` / `.parity.txt` / `.analysis.txt` 与 `analysis/` 裁剪图；`edge/` 另有 301 的 diff/parity。
  - `drill/`：`drill-summary.json`、`freeze-v1` / `candidate-v2` / `release-v2` / `rollback-v1` / `recovered-v1` 的 `.manifest.json` + `.sha256`、`logs/01–13`。
  - `edge/`：`gpu-batch.log`、`exit1-redirect-repro.txt`、`diff-301.txt`、`parity-301.txt`、`legacy-gpu/`（旧端 300/301 复跑）、`legacy-cpu/`（旧端 301 CPU）、`xgc-gpu/`（XGC 300/301 单场景回放）；`gpu-timeline.txt` 为批次 1 时间线。
- 原始运行目录（验收机，`tmp/` 不入库）：`tmp/xgc-m6-real/20261217-2348/`（`check.log`、`migrate*.log`、`migrated/`、`legacy-check.log`、`legacy-cpu/`、`legacy-gpu/`、`xgc-gpu/`、`cooked/`、`xgc-replay-cpu/`、`xgc-cpu-edge/`、`deliverable/package`、`drill/` 及其 `drill-attempt1/`、`drill-attempt2-wrong-frames/`、`legacy-lighthouse-entry/`、`diff/`、`edge/`（含 `edge/cooked/voyage-895-r{1,2}.log` 与失败重定向的负控）、`gpu-timeline.txt`）与 `tmp/xgc-m6-real/repro-20261218-001329/`。
- 项目与迁移：`xgc/acceptance/real-project/{generate.py,README.md,LanternHarbor/,LanternHarbor-xgc/,inputs/,migration/}`。
- 脚本：`xgc/acceptance/m6-real/{repro.sh,publish_rollback_drill.py,analyze_diff.py}`。

### 关键哈希速查

| 对象 | SHA-256 / 值 |
|---|---|
| 迁移源树 `LanternHarbor/` 迁移产物（41 文件，除锁） | 树摘要 `5ba23d291cf65073077762910e6b78ad5a549f4fadb249fcde4d9b2a768eade6`（两次独立生成/迁移相同） |
| `project.xgc` | `63f05aa5ba9f4b3bc923a3695e19fb4834eae0659f7505f6bce6788ae43e46c2` |
| `entity-id-map.json` | `674447aa267634092a3133b68c9a0750e47c00fadf4a2aca95b95fde1bb04841` |
| 冻结核（v1）包清单 | `84dad624c882f3209a6a33118125ccdbf320fc0e967c68ee2931acd33742e911`（36 文件） |
| 候选 / 发布 v2 包清单 | `ade6e94d0b9b11ec10bcaf9fe30ba5971d36041af6a3b496fcdc5199521b42f1` |
| v1 / 回滚 / 恢复包清单 | 均 `84dad624…` |
| 回放终态世界哈希 | `ae1dbd92756eec12`（v1）；`8e7aad9759e1b36a`（v2） |
| 原生 trace（CPU=GPU） | `7e0f94097acbe9750bc9560c54e09c72da5e34d7ef1f842f14ad4d7cdd933b39` |
| 整包 trace（CPU=GPU） | `f7228764e4b5d09a6768cc2637746e835257ab23d1c02ab3782724e75c0cdb78` |
| 旧端 harbor-300 PNG（r1=r2） | `6db86309f9940a545dd6991a2ae918bf75c23492b6f81c8d0faedaf0ff5a46e5` |
| 旧端 lighthouse-350 PNG（r1=r2） | `75b16565b398f421b9349b627ec29ecf90bed3f997dacbe9c7740190e828ad08` |
| XGC frame-300 PNG（原生=整包，r1=r2） | `c24c0df569d9ebae56dab279da0a570184ec5b3e8e3025e867a595e02deabd72` |
| XGC frame-560 PNG（原生=整包，r1=r2） | `5d97652e6184f72f60709f1f2503d2e40a02e034f575161c74333412ccdab614` |
| XGC frame-895 PNG（原生=整包，r1=r2） | `ac4db8752b462937b01f6917c1df5cba94d9fe05931a4fb0cb44b89680a8ad1f` |
| 复跑 `repro-20261218-001329` | native trace = `7e0f9409…`、cooked trace = `f7228764…`、迁移树摘要 = `5ba23d29…`、freeze 包 = `84dad624…`、v2 包 = `ade6e94d…`、drill 13 步全过 |

> 哈希细节与逐字节一致性以 `evidence/`、`tmp/xgc-m6-real/20261217-2348/` 与 `repro-20261218-001329/` 中的文件实算为准；本轮对拍全部用 `sha256sum` / Python `hashlib` 逐文件计算。`diff -r` 在 MSYS 下对可执行位/时间戳会误报差异，故以内容 SHA-256 为准。
