# XGC 用户指南

> **定位与读者**：写给第一次在 Windows 上构建、检查、运行、编辑、打包或验收 XGC 的开发者与验收执行者。这里只讲“怎么用、为什么这样用、出错先看哪里”；命令全表、JSON 字段、格式版本和契约细节放在 [reference.md](reference.md)，从旧引擎迁入的步骤放在 [migration-guide.md](migration-guide.md)。文档基准时间为 2026-12-17；割接整体状态与最新证据始终以 [CUTOVER.md](../CUTOVER.md) 和 [STATUS.md](../STATUS.md) 为准。

XGC 是 XGameEngine 仓库里的独立 Rust workspace（`xgc/`），不是旧 `xgame-*` crate 的改名。它有自己的项目清单、场景/预制体格式、CLI、MCP 工具面和验收目录；旧端仍在旧 workspace 里，两者在割接完成前并存。理解这一点，后面许多“为什么”就顺了：**两套实现不并行进同一个运行时，迁移是一次性写新目录，回滚靠保留旧端与旧包。**

---

## 1. 环境要求

| 项 | 要求 / 本仓库事实 |
|---|---|
| 操作系统 | Windows 10/11 x64（MSVC 工具链，`x86_64-pc-windows-msvc`）。CI 固定 `windows-latest`。 |
| Rust | 稳定版；CI 固定 `1.95.0`（见 [xgc.yml](../../.github/workflows/xgc.yml)）。`xgc/` 下没有 `rust-toolchain.toml`，本地版本以能通过 `--locked` 构建为准。 |
| Cargo | 本机实测使用 `C:\Users\Administrator\.cargo\bin\cargo.exe`；命令示例默认从仓库根目录执行。 |
| 网络/依赖 | 本仓库使用 `--locked --offline`：`--locked` 保证不改 `Cargo.lock`，`--offline` 只用本机已缓存的 crate。CI 有网络，命令只带 `--locked`（见 CI 文件）。 |
| GPU | 无头渲染、截图、`gate`、`run`/`trace`/`render-frame` 和 GPU 集成测试需要可用的图形适配器（wgpu / DX12 或 Vulkan）。`xgc gpu-env` 可探测当前适配器。 |
| 串行测试 | 本机 GPU 集成测试必须限制并发（仓库约定 `RUST_TEST_THREADS=1`：并行建两个 headless GPU 设备会死锁）；CPU 测试可以在 CI 里并行跑。 |
| 工作区 | `xgc/` 独立 workspace，共 17 个成员 crate（`xgc-base` / `xgc-reflect` / `xgc-reflect-derive` / `xgc-world` / `xgc-store` / `xgc-sim` / `xgc-agent` / `xgc-asset` / `xgc-render` / `xgc-migrate` / `xgc-script` / `xgc-editor` / `xgc-host` / `xgc-audio` / `xgc-cli` / `xgc-player` / `xgc-xtask`）。 |

CI 文件头部注释仍写“15 个 crate”，那是旧注释；以 `xgc/Cargo.toml` 的成员表为准。仓库没有为 XGC 提供 `一键构建.cmd` 一类总构建脚本；发布产物通过 `xgc cook` / `xgc pack` 生成（见 §9）。

---

## 2. 构建

在仓库根目录执行（与 `m2-course` README 的写法一致）：

```powershell
# 只检查类型，最快
cargo check --manifest-path xgc/Cargo.toml --workspace --all-targets --locked --offline -j 1

# 严格 Clippy（仓库硬要求 0 警告）
cargo clippy --manifest-path xgc/Cargo.toml --workspace --all-targets --locked --offline -j 1 -- -D warnings

# 构建 CLI、播放器、编辑器（开发用 debug 二进制）
cargo build --manifest-path xgc/Cargo.toml --locked --offline -j 1 -p xgc-cli -p xgc-player -p xgc-editor
```

也可以先 `cd xgc`，之后的命令都省掉 `--manifest-path`。产物位置：

- `xgc/target/debug/xgc.exe`：CLI（所有子命令）
- `xgc/target/debug/xgc-player.exe`：独立游戏播放器
- `xgc/target/debug/xgc-editor.exe`：编辑器
- `xgc/target/release/` 下的同名文件：release 构建；本仓库当前检出的 `release` 二进制可能早于源码（本轮实测 `xgc.exe` 为 12-09，而 `debug` 为 12-17），**核对新行为请优先用本轮 debug 构建或重新构建**，不要默认 release 是最新。

> **为什么强调 `--locked --offline` 与串行？** `--locked` 防止顺手升级依赖从而改变数值/格式行为；`--offline` 让验收可复现且不依赖网络。GPU 测试并行时会同时创建多个 headless 设备，本机实测会死锁，因此“串行测试”不是保守习惯而是硬约束。

---

## 3. 五分钟上手

```powershell
# 用 debug 二进制；先看格式说明与调度计划（不需要项目）
.\xgc\target\debug\xgc.exe schema
.\xgc\target\debug\xgc.exe plan

# 跑内置演示世界 60 帧（不需要项目与资产）
.\xgc\target\debug\xgc.exe run 60

# 体检一个项目（只读）
.\xgc\target\debug\xgc.exe check projects\XGame
```

- `xgc schema` 打印当前场景 schema（31 个内建类型，本轮实测输出 81,618 字节，含末尾换行）；是 `--export-schema` 在旧端做过的事在 XGC 的唯一入口。它不接受旧端 `xgame-editor --export-schema` 那种参数。
- `xgc plan` 打印默认调度：本轮实测 **15 个系统 / 11 个批 + 宿主阶段**（两个本轮二进制一致）。`CUTOVER.md` 里还留着“16 系统 / 12 批”的旧记录，`README.md` 的 15 个系统与现状一致但其他数字滞后，见 [reference.md](reference.md) §8。
- 顶层 `xgc --help` 只列了 21 个子命令，落后于源码（实际注册 35 个）；**不要用顶层 help 判断能力边界**，以 [reference.md](reference.md) 的清单、各模块 usage 字符串和源码为准。`--help` 与无参调用都以退出码 2 结束。

---

## 4. `xgc check`：先体检，再谈运行

`xgc check` 是 XGC 的只读体检入口，也是迁移前后最常用的一条命令：

```powershell
# 体检旧端项目（迁移源）
.\xgc\target\debug\xgc.exe check projects\XGame

# 体检 XGC 原生项目（迁移输出或新建项目）
.\xgc\target\debug\xgc.exe check tmp\xgc-m6-docs\xgame
.\xgc\target\debug\xgc.exe check tmp\xgc-m6-docs\xgame\project.xgc
```

- 传入目录时，只要目录里有 `project.xgc` 就按原生格式检查；没有原生清单的旧项目按旧端格式检查。
- 检查内容（以 [CUTOVER.md](../CUTOVER.md)“项目只读检查”为准）：清单里的场景、原生预制体、父子关系、跨文件实体 ID、预制体来源、GUID 与项目相对路径引用、清单登记的输入映射；对引用的 Lua 脚本按解析后路径去重并编译。
- **只读**：不写场景、不补 `.meta`、不建锁文件。允许写盘的入口只有迁移、编辑器、Agent 的 `edit.apply` 与运行期存档；`xgc check` 与播放器都走只读入口（[CUTOVER.md](../CUTOVER.md)“事务回滚”与“项目只读检查”两节）。
- 实测：迁移后的 XGame 输出 `check: project=XGame scenes=4 entities=35 prefabs=1 scripts=8 assets=18 problems=0`，随后 `check: OK`，退出码 0；把旧项目做成只有旧组件、没有插件映射时，`check` 会报 `MIGRATE.PLUGIN_MAPPING_MISSING` 并以 2 退出（`problems=2`）。
- 用法错误、发现体检问题（含不安全路径 `unsafe_paths`）都走退出码 2；不要用“退出码 2 = 工具坏了”来判断。

**常见问题**：缺资产、缺脚本、`guid://` 指向不存在的资产、`parent` 指向不存在的实体、重复 ID、`u64::MAX` 哨兵 ID、Windows 保留设备名或 `..` 越界路径、未列入 `build_order` 的场景（只提示，不算问题），都会在 `check` 里以 `问题代码 + 位置` 的形式列出。先修到 `problems=0` 再继续。

---

## 5. 编辑器（`xgc-editor`）

```powershell
# 打开项目目录、project.xgc 或单个世界 JSON
.\xgc\target\debug\xgc-editor.exe tmp\xgc-m6-docs\xgame

# 项目带原生行为 DLL 时，预览/播放必须先显式授权
.\xgc\target\debug\xgc-editor.exe tmp\xgc-m6-docs\xgame `
  --trust-native-plugin "<DLL 的 SHA-256>:<插件描述 JSON 的 SHA-256>"
```

- 参数只有“项目目录 / `project.xgc` / 世界 `.json`”与可重复的 `--trust-native-plugin`；**旧端的 `--check`、`--export-schema`、`--export-script-api`、`--migrate-assets` 等参数已不在 XGC 编辑器上**，对应能力分别归 `xgc check`、`xgc schema`、`xgc migrate`。
- 编辑器与独立播放器跑同一段 `World::update`（`xgc-runtime`/`xgc-world` 的默认调度）——因此 Play 里看到的行为与独立游戏一致，不要期待在编辑器里另有一条“编辑器物理”。
- Inspector 由反射 schema 生成：字段边界、默认值、单位、步长、分组、只读标记来自组件声明，与 MCP 的 `engine.describe`、查询和命令计划同源。只读字段（例如动画转场运行态）只能看，不能通过面板写入。
- 编辑写盘走“项目锁 + 原文件备份 + 逐文件替换”的事务；中断后重新进入会先恢复未完成事务。跨文件写入失败（例如场景文件被占用）会回滚已写文件（[CUTOVER.md](../CUTOVER.md)“事务回滚”）。**取消登记的场景即使文件仍在，也会被作者入口拒绝**——删场景要走编辑器/Agent 的登记流程，不能只在磁盘上删文件。
- 原生插件：编辑入口**不装载 DLL**（只读插件文件，用来展示组件与执行打包/体检）；只有进入播放/预览/独立播放器/Agent 预览时才校验显式授权。授权参数是 `--trust-native-plugin <DLL SHA-256>:<元数据 SHA-256>`，两段都是小写十六进制，缺一不可；没有授权时预览原生行为会失败，而不是静默跳过组件。
- 预制体字段级还原：在 Inspector 字段右键选 `Revert field`（无头对应 MCP `edit_plan_prefab_field_revert`）；整树 Revert 已通过 `edit.plan_prefab_revert` + `edit.apply`（三入口字节一致，2026-12-18 收口）。**结构性 Apply、视口变换无头等价，以及变体本身的 `Apply`、结构覆盖与嵌套实例仍标“待验收”**，不要把它们当作已完成的替代工作流（见 [CUTOVER.md](../CUTOVER.md) 复验纪要与“预制体”段）。

---

## 6. 独立游戏与播放器（`xgc-player`）

**先澄清一个容易踩的坑**：`xgc play` 是音频试听子命令（加载 WAV 播放），不是“启动游戏”；跑独立游戏用 `xgc-player`，或在打包后交给 `xgc run-cooked` / `xgc-player <cooked 目录>`。

```powershell
# 直接跑项目（无需先打包）
.\xgc\target\debug\xgc-player.exe tmp\xgc-m6-docs\xgame

# 指定关卡、指定帧数
.\xgc\target\debug\xgc-player.exe tmp\xgc-m6-docs\xgame 300 --scene skybridge

# 原生行为项目：显式信任 DLL 与插件描述
.\xgc\target\debug\xgc-player.exe tmp\xgc-m6-docs\xgame 60 `
  --trust-native-plugin "<DLL SHA-256>:<描述 SHA-256>"

# 回放输入记录并截图（m2-course 取证用的就是这条路径）
.\xgc\target\debug\xgc-player.exe tmp\xgc-m2-course 37255 `
  --replay tmp\xgc-m2-course\input.txt tmp\xgc-m2-replay `
  --capture 1222,11795,12308,22595,23808,37255

# 游玩打包产物（整包目录，不需要源码工程）
.\xgc\target\debug\xgc-player.exe tmp\xgc-m2-package
```

- 位置参数：`<cooked 目录 | 项目目录 | project.xgc> [帧数] [--scene <场景名>]`。
- `--replay <输入> <新输出目录>` 只能指定一次，`--capture <步号,...>` 必须和 `--replay` 一起用；`--scene` 不能为空。回放格式见 [m2-course README](../acceptance/m2-course/README.md)。
- 播放器对项目与包走只读路径；存档只写 `Saves/<slot>.sav`（脚本调用存档 API 时）。
- 原生行为在打包后同样需要 `--trust-native-plugin`；`xgc run-cooked` 也接受同一授权参数。授权是“本次启动的显式授权”，不是把项目标记成永久可信，也不是插件签名证书。

---

## 7. CLI 与 MCP 使用

### 7.1 常用 CLI 流程

```powershell
# 旧项目 -> 新项目（先干跑，再正式；详见迁移指南）
.\xgc\target\debug\xgc.exe migrate projects\XGame tmp\xgc-m6-docs\map-dry --dry-run --plugin-map tmp\xgc-m6-docs\map\plugin-map.json
.\xgc\target\debug\xgc.exe migrate projects\XGame tmp\xgc-m6-docs\xgame --plugin-map tmp\xgc-m6-docs\map\plugin-map.json
.\xgc\target\debug\xgc.exe check tmp\xgc-m6-docs\xgame

# 运行与追踪
.\xgc\target\debug\xgc.exe run 60
.\xgc\target\debug\xgc.exe run-world <世界.json> 150
.\xgc\target\debug\xgc.exe trace <世界.json> 150
.\xgc\target\debug\xgc.exe gate <世界.json> <资产根> <参考目录>

# 打包与整包运行
.\xgc\target\debug\xgc.exe cook tmp\xgc-m6-docs\xgame tmp\xgc-m6-docs\cook
.\xgc\target\debug\xgc.exe pack tmp\xgc-m6-docs\xgame tmp\xgc-m6-docs\package
.\xgc\target\debug\xgc.exe run-cooked tmp\xgc-m6-docs\package
```

完整 35 个子命令、参数与退出码见 [reference.md](reference.md) §2。本轮实测过的少数组（`schema`、`plan`、`check`、`migrate`、`verify-migration` 的无参用法、`mcp`、`script-check`）在 reference 里单列实测记录；其余命令的用途与参数来源标注为模块 usage / 源码，未逐项在本轮重跑。

### 7.2 MCP（`xgc mcp`）

```powershell
# stdio JSON-RPC 服务；一行一个 JSON 消息
.\xgc\target\debug\xgc.exe mcp --project tmp\xgc-m6-docs\xgame
```

发送两条消息即可看到工具面（`params` 省略或传 `{}` 均可）：

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}
{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}
```

- `initialize` 的响应里 `serverInfo.name = "xgc"`、`serverInfo.version = "0.1.0"`（本轮实测）；协议标识 `xgc.agent/1` 出现在初始化结果的 `instructions` 中。协议版本协商支持 `2024-11-05` / `2025-03-26` / `2025-06-18`：客户端请求其中之一就原样回显，否则用 `2024-11-05`。
- 2026-12-18 收口实测 `tools/list` 为 **24 项**（23:38 为 23 项；M3 的 `edit.plan_prefab_revert` 落地后重建 debug 并重测为 24 项，含该工具；完整清单见 reference）；以 `xgc mcp` 的 `tools/list` 实测为准。若之后再加 transform 计划可能到 25，未定；不要写死 23 或 24 作为长期常量。
- 工具名规则：JSON-RPC 方法里的 `.` 换成 `_`（`world.get` → `world_get`）；`tools/call` 的 `name` 用下划线名，`arguments` 用方法输入 schema。所有工具调用都包在 `tools/call` 里，成功结果为 `isError: false` 的文本内容（JSON 字符串或“列/行/紧凑”文本），工具业务拒绝为 `isError: true`，而不是 JSON-RPC 错误。
- 本地 stdio 服务不监听网络、没有认证；能启动进程并由客户端的 `--project` 指定项目就是信任边界。带原生插件的项目做预览/运行类调用（如 `sim.run`）时同样需要 `--trust-native-plugin`；`edit.*`/读类工具不会因文件摘要匹配就获得执行 DLL 的权限（[CUTOVER.md](../CUTOVER.md)“项目声明与离线体检”）。
- 典型顺序：`world.load`（或启动时 `--project`）→ `world.query` / `world.get` → `edit.plan` → `edit.apply` → 需要时 `edit.revert` / `edit.undo` → `world.save`。无头回放用 `sim.run {record:true}` 拿 `trace_id`，再 `sim.replay` 或 `engine.replay`。工具契约与字段见 [reference.md](reference.md) §3。

---

## 8. 项目目录与格式版本

迁移后的 XGame 项目长这样（本轮实测）：

```text
tmp/xgc-m6-docs/xgame/
├── project.xgc                 # 项目清单，格式版本 4
├── scenes/                     # 世界文件，格式版本 7（JSON 包络）
│   ├── showcase.json
│   ├── character.json
│   ├── components.json
│   └── sandbox.json
├── Prefabs/Pillar.prefab.json  # 预制体，格式版本 8（+ .meta）
├── Scripts/*.lua               # 旧端脚本原样迁入（+ .meta）
├── Resources/                  # 模型 / 纹理 / 音频（+ .meta）
├── Plugins/                    # 原生行为：behaviors.json + behaviors.dll
├── input.ron                   # 输入映射
├── entity-id-map.json          # 旧 ID -> 新 ID 审计映射（格式 1）
└── .xgc-project.lock           # 写入协调锁（体检/播放只读，可不存在）
```

- 旧端项目的 `project.ron` + `Scenes/*.ron`（场景格式 2）+ `Prefabs/*.ron`（v6）不再被运行时读取；`xgc migrate` 是唯一读取它们并输出新目录的入口。迁移输出是**新目录**，旧项目在流程上只读不动；CUTOVER 对原生项目 v6 预制体升级记录过源目录逐字节核对，旧 RON 迁移的源目录逐字节核对本轮未重做（以 CUTOVER 为准）。
- 清单里的 `scene_catalog`：`entry_scene` 是唯一启动来源，`build_order` 是关卡顺序（下标从 0 起，未配置即空，不退回 `entry_scene`），`files` 把旧 RON 逻辑路径映射到新 `scenes/*.json`。`scene_catalog.build_order` 与 `entry_scene` 都是 `project.xgc` v4 的必填内容。
- 旧格式只在 `xgc migrate` 里出现：场景 v2 / 旧项目 RON 是迁移输入；XGC 原生项目 `project.xgc` v1–v3 也由同一个 `migrate` 升级到 v4（保留逻辑名、入口、构建顺序、ID 水位；v1/v2 的差异见迁移指南）。
- 为什么不保留运行时旧格式兼容：见 §10。

---

## 9. 示例、验收演练与打包

### 9.1 现成参考

- **验收参考集**：[xgc/acceptance/README.md](../acceptance/README.md) 与 `xgc/acceptance/`（`trace.txt` 逐帧参考、`frame-1/150/200/300.png` 四张 1280×720 参考帧）。README 描述了用旧端重生成参考的脚本，以及 `xgc gate` 的默认阈值（总差异 2%，结构性 0.5%）。**当前提交的 `acceptance/` 目录里没有 `env.json` / `showcase.json`**：按 README 的流程，它们需要本机重跑生成并确认后才发布；跨 GPU/驱动/字体时整片 ±1 舍入会抬高总差异，必须重生成参考图，不能拿别机图硬比。`xgc/acceptance/` 下 `m1/`、`m6-real/`、`real-project/` 是 2026-12-17 晚并行切片的取证目录，不是原始参考集的一部分，以 lead 收口后的 CUTOVER 为准。
- **三关完整样例**：[xgc/acceptance/m2-course/README.md](../acceptance/m2-course/README.md)（“远岸接力”）：从迁出的 XGame 角色/HUD/音频生成三关独立项目，附 `verify.ps1`、`input.txt`（37,255 步输入记录）、`golden/` 参考与整包/窗口/无头两条路径；窗口回放约 10 分 21 秒。
- **原生行为迁移样例**：[xgc/examples/behaviors-plugin/README.md](../examples/behaviors-plugin/README.md)，演示旧 `Spinner` / `Bobber` 组件怎样经 `--plugin-map` 一次迁到原生行为，以及怎样准备 `plugin-map.json` 和授权哈希。
- **旧端约束与取舍**：[Docs/引擎框架设计.md](../../Docs/引擎框架设计.md) §15.5–§15.7、[Docs/架构收敛约定.md](../../Docs/架构收敛约定.md)、[CUTOVER.md](../CUTOVER.md) 的各轮记录与 S1–S6 基线。

### 9.2 验收演练的最小命令集

```powershell
# 1) 迁移并体检（示例 map 由 behaviors 样例生成，映射 XGame 的 Spinner/Bobber；完整步骤见 behaviors README）
.\xgc\target\debug\xgc.exe migrate projects\XGame tmp\xgc-m6-docs\xgame --plugin-map tmp\xgc-m6-docs\map\plugin-map.json
.\xgc\target\debug\xgc.exe check tmp\xgc-m6-docs\xgame

# 2) 从旧端 showcase 生成世界 JSON 并跑视觉门禁
.\xgc\target\debug\xgc.exe migrate projects\XGame\Scenes\showcase.ron tmp\xshowcase.json
.\xgc\target\debug\xgc.exe gate tmp\xshowcase.json projects\XGame xgc\acceptance

# 3) 打包并整包运行
.\xgc\target\debug\xgc.exe pack tmp\xgc-m6-docs\xgame tmp\xgc-m6-docs\package
.\xgc\target\debug\xgc.exe run-cooked tmp\xgc-m6-docs\package 60
```

`gate` 的参考目录里要有 `trace.txt` 与 `frame-<N>.png|ppm`；帧号必须从 0 连续，退出码 0 = 全过、1 = 有未通过项、2 = 用法/IO/GPU/空参考目录。三关样例的完整重跑用：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File xgc/acceptance/m2-course/verify.ps1 -OutDir tmp/xgc-m2-recheck -PluginMap $map
```

### 9.3 测试

```powershell
# 全工作区（建议串行；CI 的 CPU 测试可以并行）
$env:RUST_TEST_THREADS = "1"
cargo test --manifest-path xgc/Cargo.toml --workspace --locked --offline -j 1

# 单 crate / 单测试
cargo test --manifest-path xgc/Cargo.toml --locked --offline -p xgc-cli --test migrate_project
cargo test --manifest-path xgc/Cargo.toml --locked --offline -p xgc-agent --test mcp

# 仓库门禁（从仓库根执行）
powershell -File tools/check-docs.ps1 -Enforce
powershell -File tools/check-no-compat.ps1 -Enforce
cargo run --manifest-path xgc/Cargo.toml --locked --offline -p xgc-xtask -- check
```

- **不要引用固定的“通过测试数”**：`xgc/README.md` 的“626 passed / 1 ignored”、`STATUS.md` 的流水、`CUTOVER.md` 不同轮次的 948/1,090/1,132/1,148/1,155 都是各自时间点的数字，互相不一致。文档基准时刻的最新记录是 `CUTOVER.md` 的 2026-12-18 第二轮 234 个测试目标 / 1,202 通过 / 0 失败 / 39 默认忽略（`full-tests-r3.log`），实际以最新一次实跑日志为准。
- 仓库门禁当前实测（2026-12-17 晚）：`check-docs.ps1 -Enforce` 0 错误 0 警告；`check-no-compat.ps1 -Enforce` 471 处命中、在基线内（CUTOVER 记录的最近值，基线只许降）。
- 文档门禁只扫描根 `*.md` 与 `Docs/*.md`；`xgc/docs/*.md` 不在它的扫描范围内，因此本目录的相对链接由本轮临时脚本另行核对（见 [README.md](README.md) 的维护说明）。CI 的 `xgc.yml` 只跑 CPU 子集与少量 CLI 冒烟，不跑 GPU 截图、性能基准和 `fmt`（[CUTOVER.md](../CUTOVER.md)“CI 门禁”）。

### 9.4 打包与发布

- `xgc cook <项目根> <输出目录>`：生成构建产物（`cook.json` 格式 3，世界编成 `Worlds/*.xgb` 的 XGCB v8 等；**两个位置参数**，不是单参数）；`xgc pack <项目目录或 project.xgc> <输出目录>`：把 cook 产物、资产、脚本、输入、清单与原生插件打成自包含包；也支持单世界形式 `xgc pack <世界.json> <项目根> <输出目录>`。
- 包内清单/哈希覆盖场景目录、ID 水位、输入、渲染、碰撞与文件表；完整性或授权失败退出 1，CLI 参数/场景/步数错误退出 2。**打包失败会保留上一次的输出**；重复打包时按“事务标记 / 正式输出 / previous”恢复，不能手动删同名目录绕过事务（[CUTOVER.md](../CUTOVER.md)“两个打包入口共用同一暂存与锁”与“原生行为整项目包”）。
- 原生行为包收录行为 DLL 与**原始**插件描述 JSON，二者哈希都进清单；运行整包时必须提供与清单一致的 `--trust-native-plugin` 哈希。构建/打包只读插件文件，不加载 DLL。
- **冻结/发布/回滚没有独立 CLI**：没有 `xgc freeze` / `xgc rollback` 子命令；“回滚”在工程上是保留旧端仓库/tag 与上一份可运行包（或直接切回旧端），在写入层是项目事务回滚与 `xgc pack` 的旧输出保留。**包级演练已在 LanternHarbor 上通过**（冻结包 → 发布 v2 → 回滚冻结包 → 重放 → 中断恢复 → 篡改拒载 → `check` 退出 2，13 步 / 16 断言；[m6-real README](../acceptance/m6-real/README.md)）；仍缺插件授权包与“新旧包实际替换并存”演练，且 G1 cooked 音频闭包、G2 编辑器无头/截图、G3 严格 parity 未达。演练步骤与边界见 [migration-guide.md](migration-guide.md) §8。

---

## 10. 设计取舍：为什么这样用

**为什么没有运行时旧格式兼容？** 这是仓库的硬规则（[Docs/架构收敛约定.md](../../Docs/架构收敛约定.md) 与根 [AGENTS.md](../../AGENTS.md)）：一个概念只允许一个类型、一个真相源；数据文件一次性重写，完成即删旧读取路径；禁止双读/双写/自动迁移/`serde alias`/`V2` 别名。`xgc-store` 只认当前版本（项目 v4、世界 v7、预制体 v8、XGCB v8、存档 v1），旧格式只在 `xgc migrate` 中出现；`xgc check` 遇到未知字段严格拒绝。代价是旧项目必须迁一次，收益是运行时不会出现“同一份场景两套语义”、也不会让兼容分支悄悄改变新数据的行为。旧端与旧包继续留在旧 workspace/tag 里承担回滚，不进入 XGC 运行时。

**为什么没有默认资产/默认项目（以及这条口径的出处说明）？** 本仓库的现状是：`xgc/` workspace 不携带游戏资产目录或默认示例场景；资产身份是项目内 `.meta` + `guid://`，引用解析只认项目清单的 `content` 目录与 `search_paths`，缺失就报错，没有“回退到内置资产”的分支。因此 `xgc check` 能明确把缺资产列为问题，迁移/打包也必须把资产随项目带齐，不会出现“本机恰好有默认资产所以能跑、换机就缺图”的假通过。需要说明：**当前 `xgc/README.md`、`CUTOVER.md` 与 `Docs/决策记录.md` 中没有找到“去掉默认资产”的成文决策记录**（`git log -S'默认资产'` 只命中过 S5 流式样本路径中的“默认资产路径”），上面的说法是按当前可验证行为解释的边界，不是对历史动机的补写；若 lead 有原始决策出处，应在 CUTOVER/README 里补一句指针。旧端内置图元（如 `builtin://cube`）是代码生成的几何图元，不等同于项目资产。

**为什么编辑器和播放器跑同一段 `World::update`？** 编辑器 Play、独立播放器和无头运行共用 `xgc-world`/默认调度；差别只在宿主是否收集输入、是否渲染以及是否显示 UI。这样 Play 里验证过的行为不会在独立包中漂移，也避免“编辑器能过、播放器炸”的两套逻辑（[CUTOVER.md](../CUTOVER.md) 的“默认调度”与“独立调度”记录）。代价是编辑器不能靠改宿主代码“修”某个只在 Play 出现的问题；要改就改共享的 World/系统层。

**为什么磁盘存 `guid://`、内存存项目相对路径？** GUID 是资产身份（重命名/移动文件不变），项目相对路径是热路径与渲染/脚本读取的形态；转换只在项目边界（`load_scene` / `write_scene` / `load_prefab` / `write_prefab`）发生，避免把 GUID 带进运行时与 243 个消费点。`.meta` 由显式资产操作/迁移生成，**`--check` 不生成 `.meta`**（检查必须只读）。迁移只替换字面量、不吃注释；保存会吃掉注释是已知取舍，需要保注释时走 `--migrate-assets`（旧端入口，见 CUTOVER/决策记录）。在本轮 XGC 命令面里对应的是 `xgc migrate` 读旧 RON 并写新项目，而不是在运行时替换字面量。

**为什么 `check` 和播放器只读、写入要持锁和事务？** 体检/播放可能被并行执行，也可能在用户编辑时跑；如果体检顺手补 `.meta` 或修场景，就会把“只读检查”变成隐藏写入，破坏热重载判据与证据可复现性。迁移写新目录、编辑器/Agent 写项目走同一把 `.xgc-project.lock`，跨文件写入先存原文和候选字节，失败逐文件回滚；这保证“取消登记的场景不会被旧快照写回”且中断后能恢复（[CUTOVER.md](../CUTOVER.md)“事务回滚”）。

**为什么原生插件要显式授权，且按“DLL 哈希 + 描述哈希”两段？** 插件是任意本机代码，不能因为“项目文件里写了它”就在打开项目/体检/打包时执行；把 DLL 与元数据分别钉哈希，可以让同一个 DLL 配不同组件描述时被区分开，也防止替换描述来篡改组件字段而复用已授权 DLL。`--trust-native-plugin` 只授权本次启动，不是安装信任。

**为什么证据强调“同机、串行、可复现”？** 截图有 GPU/驱动/字体差异；并发测试会抢 GPU 设备；渲染与物理默认走确定性路径（固定采样盘、无随机数、固定种子）。所以参考图要同机重生成、门禁要 `RUST_TEST_THREADS=1`、测试/验收要记录产物哈希，而不是拿别机截图做“像不像”的判断。

---

## 11. 常见错误与排查

| 现象 / 错误 | 退出码 | 原因与处理 |
|---|---|---|
| `migrate` 报 `MIGRATE.PLUGIN_MAPPING_MISSING`，如 `Scenes/components.ron:2` 的 `Spinner`、`:3` 的 `Bobber` | 2 | 旧项目有原生行为组件但没给 `--plugin-map`（或映射缺项）。按 [behaviors 样例](../examples/behaviors-plugin/README.md) 准备 `plugin-map.json`，核对每个组件、字段映射与 DLL/描述 SHA-256。**失败时不会创建目标目录，也不会写半个项目。** |
| `xgc check` 报 `problems=N`、`check: 未通过` | 2 | 按列出的问题代码逐项修；旧项目缺插件映射时先补映射再做 `check`。不要忽略 `unsafe_paths`（路径越界/保留名）。 |
| 顶层 `xgc --help` 找不到 `mcp`/`cook`/`pack` 等 | 2（help 本身） | 顶层 usage 只列 21 个旧命令，过时。用源码/参考表里的命令；help 退出码 2 是既定行为。 |
| `--trust-native-plugin` 报错“需要打开项目或登记场景” / 摘要必须是小写十六进制 | 1 或 2 | 该参数必须与 `--project`/项目/世界一起用；哈希为 64 位小写十六进制，格式 `<DLL SHA-256>:<描述 SHA-256>`。 |
| 播放器/编辑器启动后原生组件不生效或报授权失败 | 1 | 检查插件哈希是否与项目清单 `native_plugins` 一致；打包后检查包内清单；没有授权时引擎不会偷偷加载 DLL。 |
| 旧项目 `check` 报缺资产/脚本/预制体 | 2 | 资产要随旧项目目录完整存在；`search_paths` 只是读取兜底根，不代替文件；迁移会按引用复制并生成 `.meta`。 |
| `migrate` 目标已存在 / 重复升级 | 2（CUTOVER 记录） | 迁移/升级写**新目录**，不要指向已有项目；换目录重跑，不要手工清目标。原生项目重复升级被拒，旧项目同理先换空目标。 |
| `gate` 图像差异突然升高 | 1 | 优先确认 GPU/驱动/字体与参考生成时一致；跨机器必须用 README 脚本重生成参考；确认帧号从 0 连续且参考目录非空。 |
| 打包失败/上次输出被保留 | 1 或 2 | 完整性/授权失败是 1，参数/场景/步数错误是 2；旧输出保留是设计行为。检查包内文件表与哈希，不要手工删除被标记的 previous 目录。 |
| 脚本编译/语法错误 | 2 | `xgc script-check <脚本.lua>` 用与运行时相同的编译器检查；`check` 也会去重编译被引用的脚本。 |
| 测试卡死或 GPU 相关失败 | — | 先设 `RUST_TEST_THREADS=1` 重跑；确认没有别的 GPU 进程/测试并行占设备；跨机器截图差异不能当回归。 |
| 文档门禁或反兼容门禁失败 | 1 | 从仓库根重跑 `tools/check-docs.ps1 -Enforce` / `tools/check-no-compat.ps1 -Enforce`；后者基线只许降，新增命中必须解释或删除。 |

MCP 侧的错误语义不同：JSON-RPC 层错误（`-32700` 解析、`-32601` 方法不存在、`-32602` 参数/工具名/业务拒绝）与工具结果里的 `isError: true` 要分开看；详见 [reference.md](reference.md) §3。

---

## 12. 已知限制与未完成项（不要当成已完成）

- **割接整体**：`CUTOVER.md` 顶部仍是“XGC 割接验收（未完成）”，结论“完整割接尚未达成”**保留**：S1 50k 60 fps/6.7 ms、S2/S4/S5 的 p99、M3 结构性 Apply/视口等价、M6 的 G1–G3 仍未达。2026-12-18 复验纪要已收口 M1 第 9 项、M3 整树 Revert、M4、M5 S5 内存、M6 独立真实项目与包级冻结/发布/回滚演练。具体到每项，**以 CUTOVER 最新正文与复验纪要为准**，本指南不替代它。
- **性能**：分档性能预算仍有未达项：S1 50k 中位 44.6 ms（60 fps 未达、6.7 ms 未达）、S2 中位 32.7 ms、S4 host/script 70.1/70.1 ms（目标 6.7/0.5 ms）、S5 p99 4.72 ms（`PREFETCH_WORKERS=2` 为 4.03 ms，目标 ≤4 ms）；S5 内存 0.84 GiB（≤2 GiB 已达标）。基础计量（M0）四项达标。不要把 60 FPS 当作所有档位的现状承诺。
- **预制体/变体**：普通资产与 `guid://` 变体的字段级还原已接；整树 Revert 三入口已达标；结构性 Apply、视口变换无头等价、变体 `Apply`、结构覆盖、嵌套实例仍有“待验收”标注（CUTOVER 预制体与 Agent 小节及复验纪要）。编辑复杂预制体前先看 CUTOVER 最新状态。
- **旧端专属形态**：2D、网络、地形等旧的“未做”项仍不在 XGC；自定义 shader/材质/Rust 插件需要按新模型重写；旧 `layers` 等已知差异见 CUTOVER。
- **文档/工具滞后**：`xgc/README.md` 的“当前阶段”（626 测试、30 类型 38,848 字节、15 系统等）是历史快照，顶部已加口径指向；`STATUS.md` 是历史流水；顶层 `xgc --help` 只列 21 个命令；`CUTOVER.md` 历史段的“16 系统 / 12 批”“22 项工具”“schema 81,617 字节”对应旧快照/口径；`MCP` 工具数 22→23→**24**（含 `edit_plan_prefab_revert`），以 `tools/list` 为准；`plan` 15 系统/11 批，schema 31 类型/81,617 字节（含换行 81,618），测试数以最新全量实跑为准。历史段由复验纪要标注差异，不回改原文。
- **证据目录**：`acceptance/` 的 `env.json`/`showcase.json` 不在当前提交里；`m1/`、`m6-real/`、`real-project/` 已作为 2026-12-17/18 收口证据提交（旧参考集仍缺同机 `env.json`）；三关回放重跑耗时较长且需要图形桌面与音频设备。
- **覆盖度**：本指南不逐条展开 182 个脚本 API、全部 MCP 字段矩阵和 S1–S6 性能数字；这些分别以 [reference.md](reference.md) 的指针、源码/实测与 CUTOVER 为准。未在本轮实测的命令参数与分支已在文中标注“以源码/usage 为准”或“待验收”。
