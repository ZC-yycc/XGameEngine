# LanternHarbor —— M6 独立真实项目

`LanternHarbor`（灯港夜航）是为割接门禁**从零创作**的独立游戏项目，不是从 `projects/XGame`、`SampleScene`、`CharacterDemo`、`BehaviorsDemo` 或 `m2-course` 复制、改写、提取而来。它有自己的世界观、关卡、玩法、脚本、几何、音频、材质与预置体；唯一与外部的相似点是都使用同一套旧 XGameEngine 磁盘格式（迁移源）与同一套 XGC 迁移工具（被验对象）。

- **迁移源**（旧 XGameEngine 格式）：`xgc/acceptance/real-project/LanternHarbor/`
- **旧格式生成器**：`xgc/acceptance/real-project/generate.py`（确定性；清空并重建上面的源目录与 `inputs/`）
- **迁移输入**：`xgc/acceptance/real-project/inputs/`
- **迁移回执**：`xgc/acceptance/real-project/migration/`（旧端 check、`migrate --dry-run`、`migrate`、`xgc check` 原始日志与 `entity-id-map.json`）
- **迁移后 XGC 项目副本**：`xgc/acceptance/real-project/LanternHarbor-xgc/`（= 本轮迁移产物，仅 `.xgc-project.lock` 为路径相关锁文件）
- **本轮验收证据与说明**：`xgc/acceptance/m6-real/README.md`、`xgc/acceptance/m6-real/evidence/`、`tmp/xgc-m6-real/20261217-2348/`（首轮，G1 修复前）；**task-10 G1 修复后验证**见 `xgc/acceptance/m6-real/evidence/task10-g1/` 与 `tmp/xgc-m6-real/repro-task10-g1b/`

## 玩法与可验证结果

玩家驾驶小帆船从码头出发，在港湾里收集 3 盏漂浮的灯（靠近即可拾取），再回到码头按 `E` 启航，切入第二场景「灯塔岬」；在灯塔岬收集 2 盏灯并靠近灯塔按 `E` 点亮信标，HUD 显示航行完成。船上桅杆/帆、浮标（脚本正弦漂移）、码头、箱子（静态物理刚体）、灯塔与礁石均为真实几何与材质；音频由脚本调用 `play_sound` 播放 `bell.wav`（拾灯与点亮信标）与 `tide.wav`（启航时触发；与切场景同帧，被场景切换重置，原生回放无采样）。

可验证结果（不靠“看起来能跑”）：

| 维度 | 可观察结果 |
| --- | --- |
| 状态轨迹 | `xgc-player <项目/包> 895 --replay inputs/voyage-895.input <out>` 输出 895 行逐步 trace（场景代际、实体数、世界哈希、PCM 样本）与终态哈希 `ae1dbd92756eec12` |
| 场景切换 | 第 545 步（按 `E` 启航）切到 `Scenes/lighthouse.ron`；trace 中 `gen` 1、实体数 22；第 895 步灯塔段实体数 19 |
| 计分/状态 | Lua 日志 `Harbor: voyage started` → `Harbor: collected lantern 1/3..3/3` → `Harbor: cast off to the lighthouse` → `Lighthouse: arrived at the point` → `Lighthouse: collected lantern 1/2..2/2` → `Lighthouse: beacon lit! voyage complete`；HUD 文本随状态改变（见 m6-real README §4） |
| 音频（原生与整包） | 6 段非零 PCM，均为 `bell.wav`（港湾拾灯 3 段各 48 步、灯塔岬拾灯 2 段各 44 步、点亮信标 1 段 21 步被 895 步截断）；`tide.wav` 在启航帧触发但同帧切场景重置音频，PCM 为 0。共 2 个 WAV。G1（cooked 音频闭包）已修复：`pack` 包清单 40 文件（含 2 WAV + 2 meta），整包回放与原生回放 trace 逐字节全等（895 行、`7e0f9409…`，含 PCM；`sum(pcm_nonzero)=201703`）、0 条 `audio:` 失败（见下） |
| 画面 | 旧端同机 1280×720 截图（harbor 第 300 帧、lighthouse 第 350 帧）与 XGC 同机同分辨率同取景对照：`image-diff` 总差异 0.28% / 0.41%，均过 `gate`（结构≤0.5%、总差异≤2%）；重复运行 PNG 逐字节一致 |
| 迁移对账 | `entity-id-map.json`：2 个场景、43 个实体 1:1 映射；迁移组件 261、资源引用 52、实体引用 19、`unmatched=0` |
| 检查 | 旧端 `--check` 退出 0（`scenes=2 entities=43 lights=2 … assets=18`）；XGC `check` 退出 0（`problems=0`、`check: OK`） |

## 项目组成

旧格式源 `LanternHarbor/`（`project.ron`：`format_version: 1`、`entry_scene: "Scenes/harbor.ron"`、1280×720、`build.scenes = [harbor, lighthouse]`）：

- **场景 2 个**（`Scenes/*.ron`，旧格式 `format_version: 2`）：
  - `harbor.ron`「Lantern Harbor」：21 实体 + 1 盏方向光 `Sun`。相机、水面、码头、两根系船柱、帆船（船体/桅杆/帆）、3 盏漂浮灯、1 个浮标、2 组箱子（预制体实例，各含箱盖）、HUD（Panel/Title/Score/Hint/Button）。
  - `lighthouse.ron`「Lighthouse Point」：22 实体 + 1 盏方向光 `Moon`。相机、水面、岛、灯塔（塔身/观景台/信标灯/灯罩/顶棚）、栈桥、2 块礁石、帆船（船体/桅杆/帆）、2 盏灯、1 个浮标、HUD（Panel/Title/Score/Hint/Button）。
- **预制体 1 个**：`Prefabs/Crate.prefab.ron`（根 Crate + 子 CrateLid，两个 Mesh 组件；harbor 内以 2 个实例、4 个实体存在，带静态物理刚体）。
- **脚本 3 个**（Lua，旧端与新端通用 API 子集）：`harbor.lua`（WASD 移动、拾取判定、HUD 更新、按 E 启航切场景、音频）、`lighthouse.lua`（拾取、按 E 点亮、HUD、音频、完成判定）、`bob.lua`（浮标正弦漂移，两场景各挂 1 个）。
- **资产 18 项**（均带 `.meta`）：自写 GLB 3 个（`boat.glb` 2488 B、`crate.glb` 1856 B、`lantern.glb` 1556 B），`.mat` 9 个（buoy/crate/hull/lamp/lantern/sail/stone/water/wood），自合成 WAV 2 个（`bell.wav` 880 Hz 衰减铃、`tide.wav` 低频涌浪；`Resources/Audio/`，由 `generate.py` 纯 Python 写出）。
- **输入**：`input.ron`（MoveX/MoveY 轴 + Interact 动作）。旧端 `--input-script` 用 `"KeyW"` 等键名，XGC replay 用 `W`/`A`/`S`/`D`/`E`（egui 键名）；`inputs/*.input` 为 XGC 版，`inputs/*.json` 为旧端版。
- **组件**：`Camera`、`Mesh`+`Material` 资产引用、`Physics`、`Lua`、`Ui` 五类；没有原生 Rust 插件，因此 `--plugin-map` 与插件授权在本项目上**不适用**（授权/篡改拒绝证据由 `examples/behaviors-plugin` 与 CUTOVER 现有记录承担）。

## 复现与迁移

从仓库根执行（`cargo` 路径按验收机环境替换；本机为 `/c/Users/Administrator/.cargo/bin/cargo.exe`）：

```sh
# 1) 生成旧格式源与输入（确定性；会重建 LanternHarbor/ 与 inputs/）
python xgc/acceptance/real-project/generate.py

# 2) 旧端检查（旧二进制见 m6-real README「旧端二进制」；无旧二进制可跳过，不影响后续）
LEGACY=tmp/xgc-m6-samples-next/actual-7da5eba/legacy-build/target/debug/xgame-editor.exe
"$LEGACY" --check xgc/acceptance/real-project/LanternHarbor            # 退出 0

# 3) 迁移：dry-run → 正式（输出写到新目录，旧源只读）
mkdir -p tmp/xgc-m6-real/manual
xgc/target/debug/xgc.exe migrate --dry-run xgc/acceptance/real-project/LanternHarbor tmp/xgc-m6-real/manual/migrated/LanternHarbor
xgc/target/debug/xgc.exe migrate xgc/acceptance/real-project/LanternHarbor tmp/xgc-m6-real/manual/migrated/LanternHarbor

# 4) 检查
xgc/target/debug/xgc.exe check tmp/xgc-m6-real/manual/migrated/LanternHarbor     # 退出 0：problems=0
```

`migration/` 中保存的是 2026-12-17 23:48 首轮原始回执（21:30 构建，M4 收口前；按原样保留，不覆盖）。2026-12-18 02:47 task-10 在最终树上复跑：`lua-api: legacy=182 registered=182 missing=0 standard_only=0 extra=0`，其余数字相同（见 `tmp/xgc-m6-real/repro-task10-g1b/logs/`）。

| 文件 | 内容 | 退出码 |
| --- | --- | --- |
| `legacy-check.log` | `check: scenes=2 entities=43 lights=2 script_refs=4 audio_refs=0 material_refs=33 assets=18` / `OK (all referenced assets exist)` | 0 |
| `migrate-dryrun.log` | `migrate: project=LanternHarbor scenes=2 entities=43 copied=36 prefabs=1 prefab_entities=2 components=261 asset_references=52 entity_references=19 unmatched=0`；`lua-api: legacy=182 registered=180 missing=2 standard_only=2 extra=0`；7 条 timing 说明；无写入 | 0 |
| `migrate.log` | 同上的正式迁移；输出目录 `tmp/xgc-m6-real/20261217-2348/migrated/LanternHarbor` | 0 |
| `check.log` | `check: project=LanternHarbor scenes=2 entities=43 prefabs=1 scripts=3 assets=18 problems=0` / `check: OK` | 0 |
| `entity-id-map.json` | `format_version: 1`；harbor 1..21、lighthouse 1..22 同号映射 | — |

迁移对账要点：2 个场景 → 2 个 XGCB 世界；43 实体（21+22）ID 不变；261 个组件、52 处资产引用、19 处实体引用全部落位，`unmatched=0`；首轮回执中 `lua-api` 缺失的 2 个为 Lua 标准库符号 `error`/`warn`（`standard_only`，不阻塞；M4 收口后的最终树已为 `missing=0`）；旧脚本中的 `play_sound("Resources/Audio/bell.wav", …)` 按路径字符串保留，未被迁移器改写为 GUID 引用——这就是 G1（cooked 音频闭包）的由来。**task-10 已修复**：`cook`/`pack` 的依赖闭包扫描可达 Lua 脚本里的项目相对资产路径字面量（按 `normalize_project_relative`/`resolve_read_path` 校验真实文件，不特判 `play_sound`，不改运行时解析），两个 WAV 现随包发布；修复前红例与修复后实测见 m6-real README §5。

## 迁移产物与确定性

`LanternHarbor-xgc/`（与 `tmp/xgc-m6-real/20261217-2348/migrated/LanternHarbor`、`tmp/xgc-m6-real/repro-task10-g1b/migrated/LanternHarbor` 除 `.xgc-project.lock` 外逐文件相同）包含：

- `project.xgc`（`format_version: 4`，SHA-256 `63f05aa5ba9f4b3bc923a3695e19fb4834eae0659f7505f6bce6788ae43e46c2`）
- `scenes/harbor.json`（21 实体）、`scenes/lighthouse.json`（22 实体）——XGCB 包装，`payload.{revision,next_id,entities,environment}`
- `Prefabs/Crate.prefab.json`、`Scripts/{bob,harbor,lighthouse}.lua`、`Resources/Models/*.glb`、`Resources/Materials/*.mat`、`input.ron`
- `entity-id-map.json`（SHA-256 `674447aa267634092a3133b68c9a0750e47c00fadf4a2aca95b95fde1bb04841`）、`.xgc-project.lock`

确定性：`generate.py` 使用固定 GUID 表（`md5("xgc-m6-lantern-harbor-v1:" + key)`）与固定几何/音频字节；`migrate` 四次独立运行（23:48、00:13、01:09、02:47）的迁移产物 41 个文件（除空路径锁）逐文件 SHA-256 完全一致；按「每文件 `sha256  relpath` 行排序后拼接再 SHA-256」的口径，树摘要为 `5ae02e41b4141a27dc479388e561f639657560a62a867f9b6cea9f5c4d46b30f`（早期 README 的 `5ba23d29…` 为旧口径，已统一为可复算口径）。`repro.sh` 的逐文件对拍见 `xgc/acceptance/m6-real/README.md`。

## 边界与已知缺口

1. **cooked 音频闭包（G1，已修复；残留边界如实保留）**：修复前 `xgc pack` 只按组件 schema 的资产引用与场景/预制体依赖扫描，不扫描脚本字符串里的 `"Resources/Audio/*.wav"`，本项目两个 WAV 仅被脚本 `play_sound` 引用 → 包内无 `Resources/Audio/`、cooked 回放 `bell.wav`/`tide.wav` 读取失败（2 条 audio 失败）、PCM 全零（红例保留于 `m6-real/evidence/task10-g1/red-old/`）。**task-10 已修复**：`cook`/`pack` 依赖闭包扫描可达 Lua 脚本字符串里的项目相对资产路径字面量（`normalize_project_relative`/`resolve_read_path` 校验真实文件；不特判 `play_sound`，不改运行时解析）；修复后 `pack: 39 个文件（含 2 个 XGCB 世界）`、包清单 40 文件（含 `bell.wav`/`tide.wav` + meta）、整包回放 PCM 与原生逐行相等（6 段非零，`sum(pcm_nonzero)=201703`；`tide.wav` 在启航帧触发后同帧切场景重置音频，原生与整包 trace 第 545 步均为 0 样本，且 `tide.wav` 读取成功、0 条 `audio:` 失败）。**残留边界**：只识别字面量 + 资产扩展名白名单；运行时动态拼接路径 / 非资产扩展名文件不入包（`--check` 不校验脚本字符串存在性）。详见 m6-real README §5。
2. **严格 parity 内部线未达**：同机 300 帧 / 895 帧新旧对照过 `gate`（结构 0.0813% / 0.0353% ≤ 0.5%，总差异 0.28% / 0.41% ≤ 2%），但 `xgc parity` 默认硬线（内部结构性 ≤ 0.01%）下检测到 HUD 文字抗锯齿轮廓带 78 / 40 像素、场景内部 175 / 118 像素（0.0190% / 0.0128%）；未调阈值。
3. **旧端 lighthouse 对照方法**：旧引擎无 `--scene` 参数，灯塔截图用临时副本把 `entry_scene` 改为 `Scenes/lighthouse.ron` 后跑 350 帧（`tmp/xgc-m6-real/20261217-2348/legacy-lighthouse-entry`）；XGC 侧取 895 步回放中的第 895 帧（= 灯塔段相对第 351 步；`S` 键 274–308 后船静止，与旧 350 帧相差 1 个静止步）。
4. **编辑器**：XGC 版 `xgc-editor` 仍没有 `--headless` / `--ui-shot` / 截图参数（无头与编辑态截图仍缺）；已补**实窗**打开 + 渲染证据（2026-12-18 02:24，`XGC Editor` 1296×759，显示 Scenes `harbor`/`lighthouse`、Hierarchy 21 实体、harbor 视口与状态栏项目路径；`m6-real/evidence/g2-editor-window/`，非无头、无退出码，左上角有 DSH 悬浮层；详见 m6-real README 缺口 G2 与 A19）。
5. **旧端二进制**：来自 `tmp/xgc-m6-samples-next/actual-7da5eba/legacy-build/`（旧仓库 `7da5eba` 构建，构建脚本 `tmp/xgc-m6-samples-next/build_legacy.sh`，`build.exit.txt=0`）。本任务没有改引擎源码、旧仓库或 `CUTOVER.md`。

完整验收矩阵、哈希、日志索引、回滚演练与缺口复现见 [`../m6-real/README.md`](../m6-real/README.md)。
