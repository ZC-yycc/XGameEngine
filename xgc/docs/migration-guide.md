# XGC 迁移指南（旧 XGameEngine → XGC）

> **定位与读者**：写给要把旧 XGameEngine 项目（`projects/XGame` 一类 RON 工程）、或旧版 XGC 原生项目（`project.xgc` v1–v3）、或带旧 Rust 行为组件的项目一次性迁入 XGC 的开发者与验收执行者。这里讲清**怎么迁、迁了什么、哪些要手工补、哪些还没验收、怎样回滚**。工具全表/字段去 [reference.md](reference.md)，日常构建与运行去 [user-guide.md](user-guide.md)。**状态口径：** 本文的“已完成”只指能从源码/实测/CUTOVER 核对到证据的部分。2026-12-18 收口后：独立真实项目 LanternHarbor 迁移与包级冻结/发布/回滚演练已有回执（[m6-real README](../acceptance/m6-real/README.md)），M3 整树 Revert 三入口达标；M3 结构性 Apply/视口变换无头等价、M6 的 cooked 音频闭包/编辑器截图/严格 parity 内部线，以及 S1/S2/S4/S5 性能预算仍未达，详见 [CUTOVER.md](../CUTOVER.md)“2026-12-18 M1–M6 复验纪要”。

---

## 0. 先记住三条边界

1. **迁移是一次性的，不是运行时兼容。** XGC 运行时只认新格式（项目 v4、世界 v7、预制体 v8、XGCB v8）；旧 RON 只在 `xgc migrate` 里被读一次，迁完写进**新目录**。旧项目原样保留，旧引擎/tag 是回滚资产，不是 XGC 的兼容层。仓库硬规则见 [Docs/架构收敛约定.md](../../Docs/架构收敛约定.md) 与 [xgc/AGENTS.md](../AGENTS.md)。
2. **离线完成。** 迁移、体检、播放、打包都不需要网络；构建用 `--locked --offline`。原生行为组件必须显式提供 `--plugin-map`（组件/字段到插件描述的映射）与哈希，不会去猜、也不会在体检/迁移时加载 DLL。
3. **没验过的不要写“已验收”。** 旧的 RON 项目迁移、原生项目升级、预制体升级与 XGame 样例有实测/回归证据；**发布级冻结、整包回滚与独立真实项目**仍以 CUTOVER 收口为准（[CUTOVER.md](../CUTOVER.md)）。本指南 §8 给的是演练步骤与现状，不冒充实测通过。

---

## 1. 迁移前准备（检查清单）

- [ ] **保留旧工程**：旧仓库/tag/旧项目目录不要改；迁移只读源、只写新目标。确认磁盘空间足够（目标 + 后续打包产物）。
- [ ] **停写**：关闭旧编辑器、旧端无头进程与正在写该项目的脚本；迁移期间不要并行改旧 RON。
- [ ] **构建 XGC 工具**（仓库根，debug 足够；核对行为不要用旧 release）：
  ```powershell
  cargo build --manifest-path xgc/Cargo.toml --locked --offline -j 1 -p xgc-cli -p xgc-player -p xgc-editor
  ```
- [ ] **原生行为映射**：如果旧项目里有旧 Rust 插件挂件（如 XGame 的 `Spinner` / `Bobber`），先按 [behaviors 样例 README](../examples/behaviors-plugin/README.md) 构建行为 DLL 并生成 `plugin-map.json`（通常用样例里的 `prepare-migration.ps1`，输出到 `tmp/.../plugin-map.json`，**不入库**）。映射里的两个 SHA-256 必须分别等于 DLL 与插件描述 JSON 的实际摘要，否则迁移或后续运行会拒绝。
- [ ] **确认旧项目完整**：资产、脚本、预制体、`input.ron` 齐备；缺资产会以 `unresolved`/体检问题暴露，不要先迁再补。
- [ ] **目标目录是新的**：不要指向已有项目/已有输出；重复迁移/重复升级会被拒绝（CUTOVER 记录重复升级退出 2）。需要重跑时换新目录或先移走旧输出。
- [ ] **了解验收范围**：先读 [CUTOVER.md](../CUTOVER.md) 的样例、XGame 迁移、预制体、独立真实项目 LanternHarbor 与“2026-12-18 M1–M6 复验纪要”；本文的命令与数字与之交叉核对，差异见 §11。

示例映射（本轮生成在 `tmp/xgc-m6-docs/map/plugin-map.json`，仅作格式参考，不入库）：

```json
{
  "format_version": 1,
  "native_plugins": [
    {
      "metadata": "Plugins/behaviors.json",
      "library": "Plugins/behaviors.dll",
      "metadata_sha256": "b67f0910…（64 位小写十六进制）",
      "library_sha256": "4b1f94b6…（64 位小写十六进制）"
    }
  ],
  "components": {
    "Spinner": { "component": "behaviors.spinner", "fields": { "speed": "speed" } },
    "Bobber": { "component": "behaviors.bobber", "fields": { "amplitude": "amplitude", "hz": "hz" } }
  }
}
```

> 键名与嵌套以 [behaviors 样例](../examples/behaviors-plugin/README.md) 的生成脚本为准；`plugin-map.json` 是迁移输入，不是运行时文件。迁移只读它、校验哈希与字段；**不加载 DLL**。原生行为 DLL 的执行授权是另一件事（`--trust-native-plugin`，见 [user-guide.md](user-guide.md) §5–§6）。

---

## 2. 一次迁移流程（命令与实测回执）

以下命令从仓库根执行；`$map` 指上一步的 `plugin-map.json`，`<新目录>` 用新路径。本轮实测把 XGame 迁到 `tmp/xgc-m6-docs/xgame`，干跑目标另用 `tmp/xgc-m6-docs/map-dry`。

### 2.1 干跑（先看报告，不写盘）

```powershell
.\xgc\target\debug\xgc.exe migrate projects\XGame tmp\xgc-m6-docs\map-dry --dry-run --plugin-map $map
```

实测输出（汇总行）：

```text
migrate: project=XGame scenes=4 entities=35 copied=39 prefabs=1 prefab_entities=3 components=230 asset_references=26 entity_references=16 unmatched=0 -> …（dry-run，未写盘）
```

干跑会输出：文件/实体/组件/引用统计、`entity-id-map` 的摘要、Lua 审计、`[time]` 各阶段耗时提示、`unresolved` 清单（本次为空）。**干跑不创建目标目录、不写任何文件**；目标目录不存在是正常的。

### 2.2 正式迁移

```powershell
.\xgc\target\debug\xgc.exe migrate projects\XGame tmp\xgc-m6-docs\xgame --plugin-map $map
```

实测：退出码 0；与干跑同一组统计（`scenes=4 entities=35 … unmatched=0`）；生成 47 个文件；随后：

```powershell
.\xgc\target\debug\xgc.exe check tmp\xgc-m6-docs\xgame
# check: project=XGame scenes=4 entities=35 prefabs=1 scripts=8 assets=18 problems=0
# check: OK
```

### 2.3 不带 `--plugin-map` 会怎样

本轮实测（旧 XGame 含原生行为组件）在不给映射时，`migrate ... --dry-run` 退出码 2，打印旧项目体检未通过，并点名：

```text
MIGRATE.PLUGIN_MAPPING_MISSING … Scenes/components.ron:2 … Spinner
MIGRATE.PLUGIN_MAPPING_MISSING … Scenes/components.ron:3 … Bobber
```

**不创建目标目录，也不写半个项目。** 把映射补齐（每个旧行为组件、每个字段都有显式目标）再重跑即可。缺映射就“跳过组件/默认降级”不是设计行为——那会得到静默错误的世界。

### 2.4 迁移产物

```text
<新目录>/
├── project.xgc              # v4；scene_catalog（entry_scene + build_order + files）、content、search_paths、input、render、native_plugins
├── scenes/*.json            # 世界 v7（JSON 包络，format_version 7 / kind "world"）
├── Prefabs/*.prefab.json    # 预制体 v8（+ .meta）
├── Scripts/*.lua            # 旧脚本原样迁入（+ .meta）
├── Resources/               # 模型/纹理/音频（+ .meta；保留 glTF 外链）
├── Plugins/                 # 原生行为描述 JSON + DLL（带哈希登记）
├── input.ron                # 输入映射
├── entity-id-map.json       # 旧→新 ID 审计映射（v1）
└── .xgc-project.lock        # 写入协调锁（可不存在；只读入口不建）
```

- `project.xgc` 的 `scene_catalog.files` 把旧 RON 逻辑路径（如 `Scenes/showcase.ron`）映射到新世界（如 `scenes/showcase.json`）；`entry_scene` 是唯一启动场景，`build_order` 是关卡顺序（下标 0 起，未配置即空，不退回 `entry_scene`）。示例见 `tmp/xgc-m6-docs/xgame/project.xgc` 或源码/迁移输出。
- 迁移输出**不包含**旧 `project.ron` / `Scenes/*.ron`；XGC 运行/编辑/打包不再读旧 RON。
- 本轮未重新逐字节比对旧 XGame 源目录；CUTOVER 对“原生项目 v6 预制体升级 / 源目录逐字节核对”有记录，对旧 XGame 样例有迁移一致性记录；两者以 CUTOVER 为准。

### 2.5 单场景迁移与 `verify-migration`

- `xgc migrate <旧.ron> <新.json>` 仍支持单场景转换（`gate`/验收参考生成用它，例如 `migrate projects\XGame\Scenes\showcase.ron tmp\showcase.json`），不生成完整项目目录。完整项目请用目录形式。
- `xgc verify-migration <旧场景.ron> <世界.json>` 会把旧 RON 重新迁移后与目标世界逐实体/逐字段比对（浮点按 f32 容差）：一致打印 `verify-migration: 一致` 并退出 0；有差异打印差异并退出 1；用法/IO 错误退出 2。它只比对**单个场景**，不替代整项目的 `check`。本轮只实测了无参用法退出码 2；一致/差异分支按源码与 CUTOVER 记录。

---

## 3. 组件映射与限制

旧端组件类型在 `xgc-migrate` 里逐类一次性投影（[`xgc-migrate/src/lib.rs`](../crates/xgc-migrate/src/lib.rs) 模块文档列全：身份/名称/父子/Transform/网格/LOD/材质/相机/Lua/音频/物理/动画/角色/UI/粒子/Rust 插件）：

| 旧端 | XGC 目标 | 说明 / 注意 |
|---|---|---|
| 身份、名称、父子、`Transform` | `core.*`（实体 ID/名称/`core.parent`/`core.transform`） | 身份与父子在同一文件内重写；`Transform` 同时生成 `GlobalTransform` 初值，随后由层级系统重算。 |
| 网格 / 材质 / 相机 | `render.mesh` / `render.material` / `render.camera` 等 | 模型引用走资产 GUID；`.mat` 资产独立；旧端自定义 shader/材质要按新模型重写。 |
| 旧 `Animator` | `animation.animator` + `animation.state` + `animation.layers` + additive 字段 + 反射 `events` | 旧基础状态机一次性投影成结构化 `animation.state`；旧 `layers` 投影成 `animation.layers`；`events` 列表不参与 `state_hash`。运行时行为细节以 XGC 动画系统为准。 |
| 旧 `Character` | `physics.character` | 六个字段保留旧端缺省（1.8 / 0.3 / 0.35 / 45 / 0.02 / 0.3）；手写旧 RON 省略字段也能迁出。角色竖直/地面/台阶走 rapier 角色阶段，与旧端有已记录的数值差，见 CUTOVER。 |
| 旧 `LodGroup` | `render.lod` | 非有限距离转成表示无限距离的零值；`lod.levels` 非空时 `model` 被忽略，第 0 级 = 最近级。 |
| 旧 `ParticleEmitter` | `particle.emitter` | 确定性粒子系统（SplitMix64），形态以 XGC 源码/CUTOVER 为准。 |
| 旧 `UiElement` | `ui.element` 等 | `kind` 由内容推断；UI 文本/字体/九宫格等对齐旧端，但实现与细节差异见 CUTOVER。 |
| 旧 Rust 行为挂件（如 `Spinner`/`Bobber`） | 项目原生组件 `behaviors.*` | **唯一需要显式映射的一类**：`--plugin-map` 指定旧组件→插件组件与字段映射；插件描述 JSON + DLL 在迁移时登记进 `project.xgc.native_plugins` 并写哈希。示例中 `Spinner` 映射到 `behaviors.spinner`（`speed`，默认 75，范围 [-720,720]，单位 °/s），插件组件 ID 由插件描述分配（示例 `2147483649`），不要手写。 |
| 旧场景环境/光源 | `SceneEnvironment` / 场景级光 | 不是实体；缺省不落盘；按旧端环境与光源映射。 |
| 旧存档 | `SaveGame` v1（`Saves/<slot>.sav`） | 旧端存档有映射记录（CUTOVER 存档段）；运行时只读写 v1，不读旧存档格式。 |

**迁移报告**按类别列出映射数量、`unresolved` 与 Lua 审计；本次 XGame 样例 `unmatched=0`、`unresolved` 为空。逐字段清单以 `--dry-run` 输出为准，不要拿本文的摘要当作完整映射表。

**已知限制（以 CUTOVER 最新为准）：**

- 自定义 shader、自定义材质与旧 Rust 插件代码不能原样复用：行为要重写成原生组件（可参考 `examples/behaviors-plugin`），渲染/材质按 XGC 的 PBR + `.mat` + 渲染设置模型重写。
- 2D、地形、网络等旧端“未做”方向在 XGC 同样没有；旧插件里依赖旧 ECS/旧渲染内部 API 的代码无法机械迁移。
- 旧端 `MaterialOverride.metallic` 与“未覆盖”存在性在迁移中可能丢失（旧端 README 记录），材质视觉差异以 CUTOVER 的对比与已知限制为准。
- 角色/物理、动画事件、UI 时序、`time_scale` 等旧端语义与 XGC 的已知差异见 CUTOVER 各轮记录；迁移只保证数据与 API 名，不保证逐帧复刻旧端的所有行为细节。
- 预制体：整树 Revert 已达标；结构性 Apply、视口变换无头等价，以及变体自身的 `Apply`/结构覆盖/嵌套实例仍有“待验收”项（见 §7 与 CUTOVER）。

---

## 4. Lua 审计口径（182 个旧全局名全部有同名绑定）

迁移回执里的 Lua 审计行。M4 把 `warn`/`error` 的旧签名也接通后，最新审计是 182/182/0/0/0；2026-12-17 早先迁移留档的 `legacy=182 registered=180 missing=2 standard_only=2 extra=0` 是 M4 前的旧切片，不是现状：

```text
legacy=182 registered=182 missing=0 standard_only=0 extra=0
extra=[] xgc=[add,log,remove,set]
```

- `legacy=182`：旧引擎脚本 API 契约里的旧全局名总数（旧端 [Docs/脚本API.md](../../Docs/脚本API.md) 的 182 个函数名；旧脚本使用的名字集合以审计实现为准）。它衡量“旧脚本可能调用的全局名”，不是“XGC 现在实现了 182 个不同功能”。
- `registered=182`：XGC 当前注册、且与旧名同名的绑定数，**182 个全部接通**（含宿主/脚本层实现；以最新迁移回执为准）。M4 前 `warn`/`error` 未按旧签名注册，所以旧回执是 `180/2/2`。
- `missing=0`：没有未注册的旧名；`standard_only=0`、`extra=[]`，18 个分类的 `absent` 全为空。旧切片里的 `missing=2`（`standard_only=[error,warn]`）是 M4 把两个名字让给 Lua 标准库时的口径，已随旧签名接通而消失；分类行只在非空时才打印 `standard_only=[...]`。
- `warn`/`error` 的兼容语义：`warn(ctx, msg)` / `error(ctx, msg)` 首参为表 / userdata 时按旧端签名写 stderr（`[lua] warning:` / `[lua] error:`）且不抛错；首参不是表 / userdata 时原样交给 Lua 标准 `warn` / `error`（保留 `warn("@on")`/`"@off"` 开关与 `error("msg")` 抛错）。批模块只见标准库，不使用旧端包装。回归见 `crates/xgc-script/tests/legacy_logging.rs`；完整审计报告在 `tmp/xgc-m4-audit/final.md`。
- `timing`：审计/回执里另有计时与 `time_scale` 语义差异提示（XGC 的 `time_scale` 只缩放脚本可见时钟，不暂停/加速宿主物理固定步；旧端行为不同）；`[time]` 段是阶段耗时，不是性能门禁。

**出处核对**：

- 源码实现：`xgc-migrate/src/lua_api_report.rs`（报告生成）、`xgc-script` 的注册表（`lua_api.rs`/`ui_api.rs` 等的 `globals.set`）。
- 回归断言：`crates/xgc-cli/tests/migrate_project.rs` 断言 `audit.starts_with("legacy=182 registered=182 missing=0 standard_only=0 extra=0\n")` 且含 `extra=[]`（分类行仅在非空时打印，`standard_only` 为空时不再出现 `standard_only=[]`）；旧签名日志语义由 `crates/xgc-script/tests/legacy_logging.rs` 钉住。
- 历史切片：`180/2/2`（M4 前）、`178/4`（存档前）、`169/13`（raycast 前）都是中间值，不能当现状引用；CUTOVER 的 M4 段与迁移回执以最新为准。
- 本轮实测（2026-12-18 收口）：审计以 `tmp/xgc-m4-audit/final.md` 与重建后的 debug 二进制为准；若 `migrate` 回执仍打印 `180/2/2`，说明用的是旧二进制，重建后重跑复核。

**脚本迁移时的实际动作**：旧 `.lua` 脚本按原路径复制到 `Scripts/`（+ `.meta`），脚本引用的全局名保持契约不变；`xgc check` 会对被引用的 Lua 脚本按解析路径去重并编译；单个脚本可用 `xgc script-check <脚本.lua>` 预检。XGC **没有**旧端 `xgame-editor --export-script-api`；不要用旧目录里的 API 导出文件推断当前绑定，直接用迁移回执或源码。脚本语义（同帧读写、帧末命令结算、缺失实体 no-op、存档/读档帧末等）与旧端差异见 XGC 源码模块文档与 CUTOVER，不在此展开。

---

## 5. 实体 ID 与 `entity-id-map.json`

- 旧场景里的实体 ID 在迁移时会被重写成新项目内 ID；同文件与跨文件引用（父子、组件内实体引用、预制体 `source_id`）同步重写。迁移输出 `entity-id-map.json` 记录每个文件的旧 ID → 新 ID，用于审计、对表和故障排查；**不要手工编辑**，它是迁移结果不是输入。
- 本轮 XGame 实测：输入 5 个文件（4 场景 + `Prefabs/Pillar.prefab`）；映射条数 `character=6`、`components=4`、`sandbox=1`、`showcase=24`、`Pillar=3`；共 38 个旧 ID；`showcase.ron` 的映射为恒等（1→1 … 24→24）；`next_entity_id` 水位为 39。恢复旧项目水位时，`migrate` 会保留/重算到所有文件最大 ID 之后；之后编辑/探针会推进它（探针副本里看到更大的 `next_entity_id` 属正常，如 42，不是迁移基准）。
- 文件结构（格式版本 1）：
  ```json
  {"format_version":1,"files":[{"source":"Scenes/character.ron","target":"scenes/character.json","ids":{"1":"1", "...":"..."}}, ...]}
  ```
- 跨进程语义：新 ID 在磁盘 JSON/MCP/CLI 中一律十进制字符串；`u64::MAX` 是坏数据哨兵（读盘即拒）；实体 ID 的持久身份跨保存/装载/进程不变，`EntityKey`（index+generation）只是运行时换代，不是持久 ID。预制体 `source_id` 是跨文件引用，**预制体不允许重复 ID 自动修复**；场景内重复 ID 会在加载边界重分配，并由 `check` 的只读诊断报出。详见 [reference.md](reference.md) §4.4。
- 原生项目升级（v1–v4）与旧 RON 迁移对 ID 的策略不同：v3/v4 保留逻辑名、入口、构建顺序与已有 ID 水位；v1/v2 按世界路径建立逻辑登记，需要恢复旧 RON 逻辑名时应从 RON 项目重新迁移。升级后仍需跑 `check` 验证跨文件引用。

---

## 6. 原生旧版本升级路径（`project.xgc` v1–v3 → v4）

XGC 原生清单当前只读写 **v4**；旧原生清单（v1–v3）和含旧版登记世界/预制体的项目，用同一个 `migrate` 升到新目录，而不是原地改：

```powershell
# 1) 干跑：检查场景、递归预制体与 ID 水位
.\xgc\target\debug\xgc.exe migrate <原生项目目录> <新目录> --dry-run
# 2) 正式发布到新目录（不带 --dry-run）
.\xgc\target\debug\xgc.exe migrate <原生项目目录> <新目录>
# 3) 只读体检新目录
.\xgc\target\debug\xgc.exe check <新目录>
```

- **v3/v4**：保留独立逻辑名、入口场景、构建顺序与已有 ID 水位。
- **v1/v2**：以原世界路径建立逻辑登记；要恢复旧 RON 逻辑名，从 RON 项目重新迁移。v1 水位取“文档游标与最大实体 ID 加一”的较大值；v2 保留原水位与已跳过的 ID。
- **旧 Rust 行为**：需显式坐标映射（`--plugin-map`），规则同 §1/§3，不加载 DLL。
- **未完成 Apply**：已有未完成 Apply 时，须先由原宿主恢复，再运行升级；迁移不会替你猜上次写到哪。
- **重复升级**：目标已存在/重复升级会被拒（CUTOVER 记录退出 2）；换新目录。
- **证据**（[CUTOVER.md](../CUTOVER.md)“原生项目 v6 预制体升级 / 原生项目升级”）：实际 XGame 的 v6 预制体升级通过干跑、独立发布与只读体检；源目录逐字节核对通过；去掉写入协调空锁后 44 个项目中仅 `Prefabs/Pillar.prefab.json` 改动；升级目标与从 RON 重迁目标逐字节一致；两条路径均 4 场景 + 1 预制体、体检 0 问题。本轮未重跑该升级样本，引用 CUTOVER 记录。

---

## 7. 预制体与变体

- 旧 RON 预制体（v6）→ XGC `Prefabs/*.prefab.json`（v8，+ `.meta`）。本轮 XGame 迁移：1 个预制体 / 3 个预制体实体（`Pillar`），映射 3 个旧 ID；场景通过 `prefab.instance` 的 `source_id` 引用，跨文件引用随迁移重写。
- 变体：通过唯一 `guid://` 引用继承普通资产或另一变体，按基资产 → 当前资产顺序应用字段覆盖；编辑器实例化与整树 Revert 使用变体自身 GUID 与继承的源 ID；覆盖通过注册表和世界字段编辑入口校验，拒绝缺失字段、只读字段、重复/重叠地址。编辑器、原生体检、`cook` 与 `pack` 共用继承解析；体检只把普通资产的拥有行计入项目 ID 和水位，打包保留可达基链的原文件与侧车。
- 普通基资产 Apply 在项目锁内校验受影响的变体；覆盖失效或来源悬空时拒绝写入。
- **字段级还原**：Inspector 字段右键 `Revert field`，无头对应 MCP `edit_plan_prefab_field_revert`（参数 `entity`、`component`、`field`，如 `events[0].time`）：按来源 ID 读取资产值，预览 `SetField`，再 `edit.apply` 提交；实体引用映射到当前实例，保留实例持久 ID、来源与相邻覆盖；值一致时为空计划（不增加撤销记录）；来源不明、只读字段或引用无法对位时拒绝。
- **整树 Revert（2026-12-18 收口）**：M3 新增 `edit.plan_prefab_revert`（工具名 `edit_plan_prefab_revert`；`tools/list` 实测 24 项含该工具），编辑器 / MCP / JSON-RPC 三入口走同一份世界计划与项目事务并字节对表；回归覆盖整树重建、ID 认回、资产新增/删除、空资产、外部父节点与世界变换保留，旧实现先红（证据 `tmp/xgc-m3-gaps/REPORT.md`）。**整树 Revert 已达标**，但这是“计划 + `edit.apply` 提交”的入口，不是一键替换 `world.restore`。
- **仍待验收**：结构性 Apply（资产结构增删后的 Apply；当前 4 处拒绝路径与红例见 `tmp/xgc-m3-gaps/REPORT.md`）、视口变换的无头等价；以及变体本身的 `Apply`、结构覆盖、嵌套实例（[CUTOVER.md](../CUTOVER.md) 预制体段）。不要让迁移/编辑流程依赖这些尚未验收的操作。

---

## 8. 冻结、发布与回滚演练（LanternHarbor 实测 + 建议步骤）

**现状（2026-12-18 收口）：**

- 没有 `xgc freeze` / `xgc rollback` 子命令，也没有一键发布脚本；发布路径是 `xgc cook`（`<项目根> <输出目录>`）→ `xgc pack`（`<项目根|project.xgc> <输出目录>`，或单世界形式）→ `xgc run-cooked <输出目录>` / `xgc-player <输出目录>`。
- 写入层已具备：项目锁 `.xgc-project.lock`、跨文件事务（原文件 + 候选字节，失败逐文件回滚，中断恢复）、打包共享暂存与 `.xgame-publish.lock`、旧输出保留（旧输出先带空事务标记移入 previous，下一次打包按“标记 / 正式 / previous”恢复；无标记的同名目录绝不删）。
- **演练已在独立真实项目 LanternHarbor 上完成（2026-12-18 00:08）**：13 步 / 16 条断言全过（`xgc/acceptance/m6-real/evidence/drill/drill-summary.json`）——冻结包 `84dad624…` → 发布 v2 `ade6e94d…`（回放 `8e7aad9759e1b36a`）→ 回滚冻结包（回放回 `ae1dbd92…`）→ 模拟中断后坏源打包失败并自动恢复上一版 → 篡改包内脚本/世界被播放器退出 1 拒绝 → 删模型后 `check` 退出 2。迁移源 `xgc/acceptance/real-project/LanternHarbor` 与旧端二进制未改；旧端仍是产品路径、旧 tag 与旧包并存（尚未发生实际替换发布，因此“新旧包并存一个版本周期”只验证到“旧端/旧包保留可运行”这一半）。
- **演练边界（不伪造通过）**：LanternHarbor 无原生插件，插件 SHA-256 授权演练不适用；G1 cooked 音频闭包缺失（脚本字符串引用的 WAV 不进包，cooked PCM 全零）；G2 编辑器无 `--headless`/`--ui-shot`，未取得编辑态截图；G3 `xgc gate` 2%/0.5% 口径通过、严格 `parity` 内部线 0.01% 未达（0.0190%/0.0128%）；G4 零分配/XG-Bench 由引擎回归与性能任务负责。详见 [m6-real README](../acceptance/m6-real/README.md)。
- 打包证据（CUTOVER 打包段）：现版原生行为包 44 个登记文件，含 4 个 XGCB 与两份原始插件文件；完整性/授权失败退出 1，CLI 参数/场景/步数错误退出 2；旧包需用当前 `cook`/`pack` 重新生成；包内哈希与插件授权必须匹配。

**演练步骤（LanternHarbor 已按此思路跑通；可照做）：**

```powershell
# 0) 冻结：记录旧端与新端各自 commit/tag、工具链版本、Cargo.lock 哈希、GPU/驱动指纹
git -C <repo> rev-parse HEAD
.\xgc\target\debug\xgc.exe gpu-env <证据目录>   # 参考集同机生成/比对用；参数见 reference

# 1) 在干净新目录迁移 + 体检（不要覆盖旧项目）
.\xgc\target\debug\xgc.exe migrate <旧项目> <冻结目录>\project --plugin-map <map>
.\xgc\target\debug\xgc.exe check <冻结目录>\project

# 2) 打包到新目录，并验证整包
.\xgc\target\debug\xgc.exe cook <冻结目录>\project <冻结目录>\cook
.\xgc\target\debug\xgc.exe pack <冻结目录>\project <冻结目录>\package
.\xgc\target\debug\xgc.exe run-cooked <冻结目录>\package 60 --trust-native-plugin "<DLL>:<描述>"   # 仅当项目带原生行为

# 3) 记录证据：check 输出、gate 结果、包内 cook.json 哈希、run-cooked 统计、回放/截图、耗时
# 4) 回滚演练：停止新包 -> 切回旧端 commit/tag 或上一份通过验收的旧包；确认旧项目/旧包未被迁移改写
```

- **回滚对象是“旧端 + 旧包”，不是 XGC 运行时读旧格式**：旧项目/旧 tag 原样保留，旧包保留可运行副本；若新包要回退到上一版 XGC，用 `pack` 的 previous/保留机制或备份目录，不要手工删正在被标记的目录。
- **冻结一致性**：旧端参考图/证据必须在同一 GPU/驱动/字体环境生成（`env.json`），否则 `gate` 总差异不可比；`xgc/acceptance/` 当前未见 `env.json`/`showcase.json`，按 [acceptance README](../acceptance/README.md) 重生成。
- **已完成与仍缺**：LanternHarbor 已有“冻结包 → 发布 v2 → 回滚冻结包 → 重放校验 → 中断恢复 → 篡改拒载 → `check` 退出 2”的完整回执（`xgc/acceptance/m6-real/evidence/drill/`，`repro.sh` 可复跑）；仍缺的是“旧端 jar/包与新端包在同一发布周期实际并存并切换”的真实发布（当前旧端仍是产品路径，未执行替换）、以及插件授权包的冻结/回滚演练。汇报时按此边界写“XGC 包级演练通过，替换发布未发生”。

---

## 9. 迁后验收清单与常见问题

**验收清单（建议按顺序）：**

1. `xgc check <新目录>` → `problems=0`、`check: OK`（退出 0）；旧项目源目录未被修改（CUTOVER 记录逐字节核对；本轮未重做）。
2. 脚本：`xgc script-check` 抽查迁移脚本；`migrate` 回执 Lua 审计核对（以最新回执为准，当前 `legacy=182 registered=182 missing=0 standard_only=0 extra=0`）。
3. 运行：`xgc-player <新目录>`（原生行为带 `--trust-native-plugin`）或 `xgc run-world` / `xgc run-scripts` / `xgc trace`；对照 CUTOVER 的样例/状态哈希。
4. 视觉/门禁：`xgc gate`（同机参考）与 `xgc parity`；跨机先重生成参考。
5. 打包：`xgc cook` → `xgc pack` → `xgc run-cooked`；核对包内文件/哈希；原生插件授权两段哈希一致。
6. 三关/独立项目：`xgc/acceptance/m2-course/verify.ps1`（约 10 分 21 秒窗口回放）或 lead 指定的独立项目取证。
7. 门禁：`tools/check-docs.ps1 -Enforce`、`tools/check-no-compat.ps1 -Enforce`、`cargo test ...`；结果与日志归档。
8. 冻结/回滚：按 §8 演练；LanternHarbor 的演练回执可作模板，替换发布与插件包演练仍需在真实发布窗口另行执行。

**常见问题：**

| 现象 | 退出码 | 处理 |
|---|---|---|
| `MIGRATE.PLUGIN_MAPPING_MISSING` 点名旧行为组件 | 2 | 补 `--plugin-map`（组件 + 字段 + 两个 SHA-256）；重跑干跑。未写目标、无半成品，可直接重跑。 |
| `unresolved` 非空 / 缺资产/脚本 | 0 干跑也会列；`check` 为 2 | 补齐旧项目资产与脚本，或修正 `search_paths`（只影响读）；不要跳过问题继续打包。 |
| 目标目录已存在 / 重复升级 | 2 | 迁移只写新目录；换目录，别手改目标或清空后复用。 |
| 原生行为迁移成功但运行报授权/加载失败 | 1 | 核对 `project.xgc.native_plugins` 与 `--trust-native-plugin` 的两段哈希（DLL 与描述 JSON），以及与 `--plugin-map` 时使用的哈希一致；缺一段或大小写不对都会被拒。 |
| 旧项目有变体/嵌套预制体，迁移后编辑报拒绝 | 1/2 或工具 `isError` | 变体 Apply/结构覆盖/嵌套实例仍待验收（§7）；先按 CUTOVER 的已验证路径操作，复杂编辑留给收口后。 |
| `xgc migrate` 成功但 `check` 报 `duplicate_ids` | 2 | 旧项目可能存在跨文件/重复 ID；迁移会做映射，但旧 RON 内重复且不可消解时需先在旧项目修正或按 CUTOVER 的 ID 规则处理；不要手改 `entity-id-map.json`。 |
| `xgc pack` 失败后目录里多了 previous/标记 | 1/2 | 设计行为：旧输出保留，下一次打包自动恢复；不要手工删 previous/标记目录。 |
| 迁移脚本里用到 `error`/`warn` | — | 两者已按旧签名重新绑定（`warn(ctx,msg)`/`error(ctx,msg)` 写 stderr 不抛错；非表首参回退 Lua 标准语义），审计 `registered=182`、`missing=0`，无需处理。 |

---

## 10. 禁止运行时兼容层与离线一次性迁入边界（原则）

- **迁移 = 替换 + 拆除**：一个概念一个类型、一个真相源；旧类型/旧文件/旧测试/旧文档不和新实现并存；禁止 `V2`/`legacy`/shim/`#[deprecated]` 别名/`serde(alias)`/双读双写/“暂时保留”。XGC 运行时只认当前版本；未知字段严格拒绝；旧格式只在 `migrate` 里出现。`tools/check-no-compat.ps1 -Enforce` 守住这条基线（只许降，不许升；本轮 471 处在基线内）。
- **一次性迁入的边界**：
  - 输入：旧 RON 项目（`project.ron` + 场景 v2 + 预制体 v6 + 资产/脚本/输入）、旧原生 `project.xgc` v1–v3 及其登记世界/预制体、显式 `--plugin-map` 与旧行为 DLL/描述。
  - 输出：全新目录（v4/v7/v8 + `.meta` + `entity-id-map.json`）；旧项目不原地改、不双写、不被 XGC 运行时读取。
  - 工具：`xgc migrate`（旧 RON/原生升级）、`xgc check`（只读体检，可读旧项目作迁移前体检；也用于 `unsafe_paths`/`duplicate_ids`）、`xgc verify-migration`（单场景逐字段比对）、`xgc script-check`（脚本预检）。
  - 回滚：靠旧端仓库/tag、旧项目和旧包并存，以及写入层事务/打包 previous；**不靠** XGC 运行时读旧格式或兼容层。
  - 离线：整个迁移/体检/播放/打包流程不需要网络；`--offline` 构建；插件执行需要显式授权，但迁移/体检/打包只读插件文件。
- **不要做的事**：把旧 `xgame-*` crate 加进 `xgc` 依赖；把旧 RON 读取/自动升级塞进编辑器、播放器、`check` 或存储层；为“先跑起来”在 XGC 里加旧组件别名/旧字段默认/双格式读取；在旧项目上原地写新格式；把 `entity-id-map.json` 当输入手改；把 `m6-real`/`m1` 等临时取证目录当仓库参考集。

---

## 11. 与其他文档的差异与待收口项

- **Lua 审计**：M4 收口后为 `182/182/0/0/0`（`extra=[]`、`xgc=[add,log,remove,set]`，18 分类 `absent` 全空；源码/回归/`tmp/xgc-m4-audit/final.md` 一致）；`180/2/2`、`178/4`、`169/13` 都是历史切片。若 `migrate` 回执仍打印旧数字，说明用的是旧二进制，重建后再跑。
- **MCP 工具数**：CUTOVER 写 22；23:38 实测 23（M3 前）；00:00 M3 落地后重建重测 24（含 `edit_plan_prefab_revert`），以 `tools/list` 实测为准（[reference.md](reference.md) §3.1）。
- **冻结/发布/回滚**：LanternHarbor 包级演练已通过（13 步 / 16 断言；`xgc/acceptance/m6-real/`），CUTOVER 已补独立真实项目与 2026-12-18 复验纪要；CUTOVER 标题/结论仍为“未完成”（性能与 M3 余项未达）。入口链接已补：根 `Docs/README.md`、根 `README.md`、`xgc/README.md` 顶部均指向 `xgc/docs/` 与 CUTOVER。
- **旧 XGame 源目录逐字节未重比对**：本轮实测的是迁移输出与 `check`、Lua 审计；源目录逐字节核对与 v6 原生升级证据引用 CUTOVER。
- **`xgc/README.md` 的“默认资产”说明**：仓库内未找到成文决策（仅 `CUTOVER.md:221` 的 S5 样本路径含“默认资产路径”）；`user-guide.md` §10 已按可验证行为解释边界并注明出处缺失，若 lead 有原始依据请补进 CUTOVER/README。
