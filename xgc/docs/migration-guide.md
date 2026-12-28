# XGC 迁移指南（旧 XGameEngine → XGC）

本指南适用于旧 XGameEngine 的 RON 工程、较早版本的 XGC 原生工程及含旧 Rust 行为组件的工程。[projects/XGame](../../projects/XGame/) 已迁为原生模板。日常打开、编辑或发布直接按[一键构建与示例工程](user-guide.md#21-一键构建与示例工程)操作。以下示例从冻结版本提取旧工程数据，用来复核迁移过程。

---

## 0. 先记住三条边界

1. **一次迁入新目录。** `xgc check` 可预检旧 RON 项目，`xgc migrate` 负责转换。运行时只认当前项目 v4、世界 v7、预制体 v9 和 XGCB v9。旧引擎和旧包的回滚与运行时分开。
2. **离线完成。** 依赖已缓存时构建用 `--locked --offline`。原生行为组件必须显式提供 `--plugin-map` 与哈希，体检和迁移都不加载 DLL。
3. **区分演练和发布。** XGame 转换结果见 §2。生产发布、回滚和分档性能验收的进度以[割接记录](../CUTOVER.md)为准。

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

### 提取冻结版本的 XGame 输入

在仓库根目录执行。脚本按 `xgame-freeze-2026-12-28` 对应的提交 `1734c51` 提取 43 个项目数据文件，逐个核对 Git 对象。已存在的目录只校验，不覆盖。浅克隆若缺少提交，先用 `git fetch origin tag xgame-freeze-2026-12-28` 取回。迁移自己的旧项目时直接将 `$source` 设为旧项目目录。

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools/restore-migration-inputs.ps1
if ($LASTEXITCODE -ne 0) { throw '冻结输入校验失败' }
$source = 'tmp\xgc-migration-inputs\XGame'
```

### 准备行为插件映射

以下命令使用[行为插件](../examples/behaviors-plugin/README.md)及其[字段映射](../examples/behaviors-plugin/migration-components.json)。请选择全新的输出目录。

```powershell
$sample = 'xgc/examples/behaviors-plugin'
cargo build --manifest-path "$sample/Cargo.toml" --release --locked --offline -j 1
if ($LASTEXITCODE -ne 0) { throw '行为插件构建失败' }
$built = "$sample/target/release/xgc_behaviors_demo.dll"
$map = & "$sample/prepare-migration.ps1" -Dll $built -OutDir 'tmp/xgc-xgame-map'
```

[准备脚本](../examples/behaviors-plugin/prepare-migration.ps1)在输出目录内生成 `plugin-map.json` 并复制 DLL 和描述。`native_plugins` 列出相对路径和两份 SHA-256，`components` 数组按 `registered_name` 选择旧组件，按 `component` 和 `fields` 指向新类型及各字段。迁移时读取映射并验证文件，执行时另需[显式授权](../examples/behaviors-plugin/README.md#迁移-xgame-项目)。

---

## 2. 一次迁移流程（命令与实测回执）

继续使用 §1 的 `$source` 和 `$map`。指定一个不存在的目标目录，先干跑，确认无遗漏后再正式写入。

### 2.1 干跑（先看报告，不写盘）

```powershell
$target = 'tmp\xgc-xgame-migrated'
.\xgc\target\debug\xgc.exe migrate $source $target --dry-run --plugin-map $map
if ($LASTEXITCODE -ne 0) { throw '迁移预检失败' }
```

实测输出（汇总行）：

```text
migrate: project=XGame scenes=4 entities=35 copied=39 prefabs=1 prefab_entities=3 components=230 asset_references=26 entity_references=16 unmatched=0 -> …（dry-run，未写盘）
```

干跑会输出：文件/实体/组件/引用统计、`entity-id-map` 的摘要、Lua 审计、`[time]` 各阶段耗时提示、`unresolved` 清单（本次为空）。**干跑不创建目标目录、不写任何文件**；目标目录不存在是正常的。

### 2.2 正式迁移

```powershell
.\xgc\target\debug\xgc.exe migrate $source $target --plugin-map $map
if ($LASTEXITCODE -ne 0) { throw '项目迁移失败' }
```

实测：退出码 0；与干跑同一组统计（`scenes=4 entities=35 … unmatched=0`）；生成 47 个文件；随后：

```powershell
.\xgc\target\debug\xgc.exe check $target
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
├── Prefabs/*.prefab.json    # 预制体 v9（+ .meta）
├── Scripts/*.lua            # 旧脚本原样迁入（+ .meta）
├── Resources/               # 模型/纹理/音频（+ .meta；保留 glTF 外链）
├── Plugins/                 # 原生行为描述 JSON + DLL（带哈希登记）
├── input.ron                # 输入映射
├── entity-id-map.json       # 旧→新 ID 审计映射（v1）
└── .xgc-project.lock        # 写入协调锁（可不存在；只读入口不建）
```

- `scene_catalog.files` 将逻辑场景名 `Scenes/showcase.ron` 映射到 `scenes/showcase.json`。`entry_scene` 决定启动场景，`build_order` 定义从 0 开始的关卡顺序。未配置时关卡表为空。参见[项目模板](../../projects/XGame/project.xgc.in)。
- 迁移输出不含旧 `project.ron` 或 `Scenes/*.ron`。运行和编辑时使用原生清单与 JSON 世界。
- 冻结版 XGame 迁移前后均通过 §1 脚本的 43 个文件校验。再次运行该脚本即可复查输入。

### 2.5 单场景迁移与 `verify-migration`

- `xgc migrate <旧.ron> <新.json>` 支持单场景转换。示例为 `.\xgc\target\debug\xgc.exe migrate "$source\Scenes\showcase.ron" tmp\showcase.json`。该命令不生成项目目录。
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
- 迁移预制体后，先核对 GUID、来源实体 ID 和外部父节点，再按 §7 验证 Revert 与 Apply。

---

## 4. Lua 审计口径（182 个旧全局名全部有同名绑定）

迁移回执里的 Lua 审计行。M4 把 `warn`/`error` 的旧签名也接通后，最新审计是 182/182/0/0/0；2026-12-17 早先迁移留档的 `legacy=182 registered=180 missing=2 standard_only=2 extra=0` 是 M4 前的旧切片，不是现状：

```text
legacy=182 registered=182 missing=0 standard_only=0 extra=0
extra=[] xgc=[add,log,remove,set]
```

- `legacy=182` 统计[旧 Lua API 名单](../crates/xgc-migrate/src/legacy_lua_api.txt)中的全局名。此计数用于核对名称覆盖，功能和时序需单独验证。
- `registered=182`：XGC 当前注册、且与旧名同名的绑定数，**182 个全部接通**（含宿主/脚本层实现；以最新迁移回执为准）。M4 前 `warn`/`error` 未按旧签名注册，所以旧回执是 `180/2/2`。
- `missing=0`：没有未注册的旧名；`standard_only=0`、`extra=[]`，18 个分类的 `absent` 全为空。旧切片里的 `missing=2`（`standard_only=[error,warn]`）是 M4 把两个名字让给 Lua 标准库时的口径，已随旧签名接通而消失；分类行只在非空时才打印 `standard_only=[...]`。
- `warn`/`error` 的兼容语义：`warn(ctx, msg)` / `error(ctx, msg)` 首参为表 / userdata 时按旧端签名写 stderr（`[lua] warning:` / `[lua] error:`）且不抛错；首参不是表 / userdata 时原样交给 Lua 标准 `warn` / `error`（保留 `warn("@on")`/`"@off"` 开关与 `error("msg")` 抛错）。批模块只见标准库，不使用旧端包装。回归见 `crates/xgc-script/tests/legacy_logging.rs`；完整审计报告在 `tmp/xgc-m4-audit/final.md`。
- `timing`：审计/回执里另有计时与 `time_scale` 语义差异提示（XGC 的 `time_scale` 只缩放脚本可见时钟，不暂停/加速宿主物理固定步；旧端行为不同）；`[time]` 段是阶段耗时，不是性能门禁。

**出处核对**：

- 源码实现：`xgc-migrate/src/lua_api_report.rs`（报告生成）、`xgc-script` 的注册表（`lua_api.rs`/`ui_api.rs` 等的 `globals.set`）。
- 回归断言：`crates/xgc-cli/tests/migrate_project.rs` 断言 `audit.starts_with("legacy=182 registered=182 missing=0 standard_only=0 extra=0\n")` 且含 `extra=[]`（分类行仅在非空时打印，`standard_only` 为空时不再出现 `standard_only=[]`）；旧签名日志语义由 `crates/xgc-script/tests/legacy_logging.rs` 钉住。
- 历史切片：`180/2/2`（M4 前）、`178/4`（存档前）、`169/13`（raycast 前）都是中间值，不能当现状引用；CUTOVER 的 M4 段与迁移回执以最新为准。
- 2026-12-28 从冻结版 XGame 复验，`migrate --dry-run` 与实际迁移均报告 `legacy=182 registered=182 missing=0 standard_only=0 extra=0`。

**脚本迁移时的实际动作**：旧 `.lua` 脚本按原路径复制到 `Scripts/`（+ `.meta`），脚本引用的全局名保持契约不变；`xgc check` 会对被引用的 Lua 脚本按解析路径去重并编译；单个脚本可用 `xgc script-check <脚本.lua>` 预检。XGC **没有**旧端 `xgame-editor --export-script-api`；不要用旧目录里的 API 导出文件推断当前绑定，直接用迁移回执或源码。脚本语义（同帧读写、帧末命令结算、缺失实体 no-op、存档/读档帧末等）与旧端差异见 XGC 源码模块文档与 CUTOVER，不在此展开。

---

## 5. 实体 ID 与 `entity-id-map.json`

- 旧场景里的实体 ID 在迁移时会被重写成新项目内 ID；同文件与跨文件引用（父子、组件内实体引用、预制体 `source_id`）同步重写。迁移输出 `entity-id-map.json` 记录每个文件的旧 ID → 新 ID，用于审计、对表和故障排查；**不要手工编辑**，它是迁移结果不是输入。
- XGame 的[实际映射](../../projects/XGame/entity-id-map.json)覆盖 4 个场景和 `Prefabs/Pillar.prefab.ron`，共 38 个 ID。`character` 分配 1–6，`components` 分配 7–10，`sandbox` 分配 11，`showcase` 分配 12–35，`Pillar` 分配 36–38。迁移结束时 `next_entity_id` 为 39。旧 `showcase` 的 1 和 30 分别对应 12 和 35。
- 文件结构节选（格式版本 1）
  ```json
  {"format_version":1,"files":[{"source":"Scenes/components.ron","target":"scenes/components.json","ids":{"1":"7","2":"8","3":"9","4":"10"}}]}
  ```
- 持久 ID 跨保存、装载与进程保持身份。`EntityKey` 的索引和代际供运行时使用。原生项目检查会报告同一世界内和跨文件的 ID 重复，不能依靠加载时自动重分配来修复。预制体 `source_id` 是跨文件引用。详见[参考手册](reference.md) §4.4。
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

- 旧 RON 预制体（v6）→ XGC `Prefabs/*.prefab.json`（v9，+ `.meta`）。本轮 XGame 迁移：1 个预制体 / 3 个预制体实体（`Pillar`），映射 3 个旧 ID；场景通过 `prefab.instance` 的 `source_id` 引用，跨文件引用随迁移重写。
- 原生项目中的 v8 普通预制体和字段变体通过上一节的离线升级命令写入新目录。v9 变体必须有 `structure`，原有字段变体的初始结构表为空。含场景来源标记的旧资产缺少每次挂载的 ID 映射，升级会拒绝，需从独立资产重新建立挂载。旧游戏包需重新构建。
- 解析、ID 所有权和嵌套实例的约束见[预制体格式](reference.md#预制体格式与挂载)。
- 普通基资产 Apply 在项目锁内校验受影响的变体；覆盖失效或来源悬空时拒绝写入。
- **字段级还原**：Inspector 字段右键 `Revert field`，无头对应 MCP `edit_plan_prefab_field_revert`（参数 `entity`、`component`、`field`，如 `events[0].time`）：按来源 ID 读取资产值，预览 `SetField`，再 `edit.apply` 提交；实体引用映射到当前实例，保留实例持久 ID、来源与相邻覆盖；值一致时为空计划（不增加撤销记录）；来源不明、只读字段或引用无法对位时拒绝。
- 整树 Revert 使用 `edit.plan_prefab_revert` 和 `edit.apply`，保留已有成员的 ID、世界变换和外部父节点。
- 编辑器、MCP 和 JSON-RPC 共用资产 Apply。检查项目是否登记、变体继承链是否完整，再按[写回流程](reference.md#将实例写回预制体资产)预览与提交。

---

## 8. 冻结、发布与回滚演练（LanternHarbor 实测 + 建议步骤）

旧引擎源码和原项目冻结在 `xgame-freeze-2026-12-28`（`1734c51`）。需要重建旧版本时，在独立目录检出该标签。当前工作区仅构建 XGC，迁移测试只需 §1 的输入文件。

- 用 `xgc pack` 构建独立发布目录，再按[发布者签名](user-guide.md#95-发布者签名)签发和验签。项目写入与发布目录交换分别加锁。发布进程中断时按[离线恢复步骤](user-guide.md#97-发布中断后离线恢复)处理。保留独立的已验收包用于业务回滚，成功打包会清理 previous。
- LanternHarbor 的[包级演练](../acceptance/m6-real/evidence/drill/drill-summary.json)覆盖 XGC 版本间回滚、中断恢复和篡改拒载。[新旧引擎隔离回滚](../acceptance/m6-real/README.md#新旧引擎隔离回滚)验证两套引擎切换和启动失败后的恢复。若隔离切换脚本本身被终止，保留原目录和两份清单摘要，按[切换脚本中断后恢复旧包](../acceptance/m6-real/README.md#切换脚本中断后恢复旧包)复验。
- LanternHarbor 无原生插件。编辑器截图、严格画面对照和性能验收以[当前复验结论](../acceptance/m6-real/README.md#0-结论摘要)为准。
- 打包证据（CUTOVER 打包段）：现版原生行为包 44 个登记文件，含 4 个 XGCB 与两份原始插件文件；完整性/授权失败退出 1，CLI 参数/场景/步数错误退出 2；已有 XGCB 包从原生项目重新运行 `xgc pack`，原生项目与场景版本不变；包内哈希与插件授权必须匹配。

**复验已迁入的 XGame**

继续使用 §1 和 §2 的 `$built`、`$sample` 和 `$target`。确认插件来自可信构建后，用同一份授权运行项目和包。打包使用整项目 `pack`，无需先运行资产型 `cook`。

```powershell
$dllHash = (Get-FileHash -LiteralPath $built).Hash.ToLowerInvariant()
$metaHash = (Get-FileHash -LiteralPath "$sample/plugin.json").Hash.ToLowerInvariant()
$trust = "${dllHash}:$metaHash"
$package = 'tmp\xgc-xgame-migrated-package'
.\xgc\target\debug\xgc-player.exe $target 300 --scene Scenes/components.ron --trust-native-plugin $trust
if ($LASTEXITCODE -ne 0) { throw '原生项目回放失败' }
.\xgc\target\debug\xgc.exe pack $target $package
if ($LASTEXITCODE -ne 0) { throw '整项目打包失败' }
.\xgc\target\debug\xgc.exe run-cooked $package 300 --scene Scenes/components.ron --trust-native-plugin $trust
if ($LASTEXITCODE -ne 0) { throw '整包回放失败' }
```

2026-12-28 在冻结输入上复核时，项目与整包运行 300 步后的摘要均为 `24cbb54fb1a09fc6`，终态为 4 个实体、1 个脚本。该结果只验证这组输入和构建的固定步回放。

- **保留独立的回滚副本**。冻结时记录版本、工具链、项目检查、构建摘要和授权来源。退回上一版 XGC 时恢复对应播放器、完整包和签名。退回旧引擎时使用旧版本自己的项目与包。请勿手动删除带事务标记的目录。
- **冻结一致性**：旧端参考图/证据必须在同一 GPU/驱动/字体环境生成（`env.json`），否则 `gate` 总差异不可比；`xgc/acceptance/` 当前未见 `env.json`/`showcase.json`，按 [acceptance README](../acceptance/README.md) 重生成。
- **验收边界**。源码冻结、样例回放和 LanternHarbor 的隔离演练分别有独立证据。正式发布周期和插件授权包的端到端回滚请看[割接记录](../CUTOVER.md)。

---

## 9. 迁后验收清单与常见问题

**验收清单（建议按顺序）：**

1. `xgc check <新目录>` 输出 `problems=0`、`check: OK`，退出 0。另核对源项目未变，冻结样例可重跑 §1 的提取脚本。
2. 脚本：`xgc script-check` 抽查迁移脚本；`migrate` 回执 Lua 审计核对（以最新回执为准，当前 `legacy=182 registered=182 missing=0 standard_only=0 extra=0`）。
3. 运行：`xgc-player <新目录>`（原生行为带 `--trust-native-plugin`）或 `xgc run-world` / `xgc run-scripts` / `xgc trace`；对照 CUTOVER 的样例/状态哈希。
4. 视觉/门禁：`xgc gate`（同机参考）与 `xgc parity`；跨机先重生成参考。
5. 整项目打包后运行 `xgc run-cooked`，核对文件哈希和插件授权。带插件项目的示例见 §8。
6. 按[三关回放](../acceptance/m2-course/README.md)或独立项目的验收程序留存证据。
7. 门禁：`tools/check-docs.ps1 -Enforce`、`tools/check-no-compat.ps1 -Enforce`、`cargo test ...`；结果与日志归档。
8. 按 §8 复核冻结和回滚。切换前保存可运行的旧端、旧包及其校验记录。

**常见问题：**

| 现象 | 退出码 | 处理 |
|---|---|---|
| `MIGRATE.PLUGIN_MAPPING_MISSING` 点名旧行为组件 | 2 | 补 `--plugin-map`（组件 + 字段 + 两个 SHA-256）；重跑干跑。未写目标、无半成品，可直接重跑。 |
| `unresolved` 非空 / 缺资产/脚本 | 0 干跑也会列；`check` 为 2 | 补齐旧项目资产与脚本，或修正 `search_paths`（只影响读）；不要跳过问题继续打包。 |
| 目标目录已存在 / 重复升级 | 2 | 迁移只写新目录；换目录，别手改目标或清空后复用。 |
| 原生行为迁移成功但运行报授权/加载失败 | 1 | 核对 `project.xgc.native_plugins` 与 `--trust-native-plugin` 的两段哈希（DLL 与描述 JSON），以及与 `--plugin-map` 时使用的哈希一致；缺一段或大小写不对都会被拒。 |
| 旧项目有变体/嵌套预制体，迁移后编辑报拒绝 | 1/2 或工具 `isError` | 检查基资产、挂载 GUID、内外层来源映射和覆盖路径，见 §7。 |
| `xgc check` 报 `project.duplicate_id` 或 `WORLD.DUP_ENTITY` | 2 | 核对项目与世界内 ID 分配。旧 RON 同文件重复时先修复源数据副本，再重新迁移。保持 `entity-id-map.json` 为只读审计记录。 |
| `xgc pack` 失败后目录里多了 previous/标记 | 1/2 | 设计行为：旧输出保留，下一次打包自动恢复；不要手工删 previous/标记目录。 |
| 迁移脚本里用到 `error`/`warn` | — | 两者已按旧签名重新绑定（`warn(ctx,msg)`/`error(ctx,msg)` 写 stderr 不抛错；非表首参回退 Lua 标准语义），审计 `registered=182`、`missing=0`，无需处理。 |

---

## 10. 禁止运行时兼容层与离线一次性迁入边界（原则）

- 一个概念只有一套实现，数据一次性迁入。XGC 运行时只认当前版本。用 `tools/check-no-compat.ps1 -Enforce` 检查旧接口残留，基线只许下降。
- **一次性迁入的边界**：
  - 输入包括旧 RON 项目、原生 `project.xgc` v1–v4 与已登记的世界和预制体。迁移旧行为还需显式提供 `--plugin-map`、XGC 插件 DLL 和原始描述。
  - 输出：全新目录（v4/v7/v9 + `.meta` + `entity-id-map.json`）；旧项目不原地改、不双写、不被 XGC 运行时读取。
  - `xgc check` 用于迁移前后的只读检查，`xgc migrate` 负责转换，`xgc verify-migration` 对照单场景，`xgc script-check` 预检脚本。
  - 业务回滚使用冻结版本或已备份的完整包。写入事务的自动恢复只负责处理中断。
  - 离线：整个迁移/体检/播放/打包流程不需要网络；`--offline` 构建；插件执行需要显式授权，但迁移/体检/打包只读插件文件。
- 保持单一运行路径。旧项目只允许离线预检和迁移，编辑器、播放器与存储层不读取旧项目。不要在源工程上原地转换，也不要把 `entity-id-map.json` 当作迁移输入手工修改。

---

## 11. 记录口径

- Lua 名称审计见 §4，早期回执里的 `180/2/2`、`178/4`、`169/13` 是历史结果。复验时先重建工具。
- 用 `tools/list` 核对目标构建的工具目录，见[参考手册](reference.md) §3.1。
- 冻结、发布与回滚见 §8。各轮测试的覆盖范围及未通过项见[割接记录](../CUTOVER.md)。
