# XGC 用户指南

在 Windows 上第一次使用 XGC，请从 §2.1 开始。需要集成工具时查[命令与契约](reference.md)，首次转换旧数据时查[迁移指南](migration-guide.md)。

仓库的引擎工作区是 [xgc/Cargo.toml](../Cargo.toml)。[XGame](../../projects/XGame/) 已迁为原生项目。旧引擎和对应工程冻结在 `xgame-freeze-2026-12-28`（`1734c51`），供独立回滚和离线迁移演练使用。

---

## 1. 环境要求

| 项 | 要求 / 本仓库事实 |
|---|---|
| 操作系统 | Windows 10/11 x64（MSVC 工具链，`x86_64-pc-windows-msvc`）。CI 固定 `windows-latest`。 |
| Rust | 稳定版；CI 固定 `1.95.0`（见 [xgc.yml](../../.github/workflows/xgc.yml)）。`xgc/` 下没有 `rust-toolchain.toml`，本地版本以能通过 `--locked` 构建为准；**2026-12-25 本机实测为 `rustc 1.98.1`，与 CI pin 存在漂移**。 |
| Cargo | 在 PowerShell 中从仓库根执行。开发命令按默认的 Cargo 输出目录编写。 |
| 网络与依赖 | 构建使用 `--locked` 固定依赖。依赖全部缓存后可加 `-Offline`，直接执行 Cargo 时用 `--offline`。 |
| GPU | 无头渲染、截图、`gate`、`run`/`trace`/`render-frame` 和 GPU 集成测试需要可用的图形适配器（wgpu / DX12 或 Vulkan）。`xgc gpu-env` 可探测当前适配器。 |
| 串行测试 | 本机 GPU 集成测试必须限制并发（仓库约定 `RUST_TEST_THREADS=1`：并行建两个 headless GPU 设备会死锁）；CPU 测试可以在 CI 里并行跑。 |
| 工作区 | `xgc/` 独立 workspace，共 17 个成员 crate（`xgc-base` / `xgc-reflect` / `xgc-reflect-derive` / `xgc-world` / `xgc-store` / `xgc-sim` / `xgc-agent` / `xgc-asset` / `xgc-render` / `xgc-migrate` / `xgc-script` / `xgc-editor` / `xgc-host` / `xgc-audio` / `xgc-cli` / `xgc-player` / `xgc-xtask`）。 |

开发和验收前请核对本机 `rustc -Vv` 和 [CI 版本](../../.github/workflows/xgc.yml)，避免把不同工具链的历史结果混在一起。

---

## 2. 构建

### 2.1 一键构建与示例工程

在仓库根目录双击 `一键构建.cmd`，或在 PowerShell 执行以下命令。依赖已缓存时可在构建命令后加 `-Offline`。

```powershell
& '.\一键构建.cmd'
if ($LASTEXITCODE -ne 0) { throw 'XGC 构建失败' }
.\dist\XGC\xgc.exe check .\dist\XGC\projects\XGame
```

构建成功后打开 `dist\XGC`。双击 `Open-Editor.cmd` 打开随包提供的项目副本，双击 `Play-XGame.cmd` 启动 `package\` 里的游戏。两个启动器使用这次构建固定的插件授权。目录还包含 `xgc-editor.exe`、`xgc-player.exe`、`xgc.exe`、`projects\XGame\` 和构建记录 `release.json`。后续构建会替换发布目录，需保留的修改请在源码项目中完成。签名发布可加 `-PublisherKey <仓库外私钥绝对路径>`，密钥和验签步骤见[发布者签名](#95-发布者签名)。

**编辑源码项目**时先执行下面的命令。它只构建行为插件并在 `projects\XGame\` 生成可打开的工程。编辑器可使用上一步生成的 `dist\XGC\xgc-editor.exe`，也可按 §2.2 构建调试版。

```powershell
& '.\一键构建.cmd' -PrepareProject
if ($LASTEXITCODE -ne 0) { throw '源码项目准备失败' }
$trust = (Get-Content -Raw -LiteralPath 'xgc\target\release\xgame-plugin-trust.txt').Trim()
.\dist\XGC\xgc-editor.exe .\projects\XGame --trust-native-plugin $trust
```

- [项目模板](../../projects/XGame/project.xgc.in)登记四个场景、内容目录和原生插件。构建把[行为描述](../examples/behaviors-plugin/plugin.json)和本次编译的 DLL 放到 `Plugins/behaviors.json`、`Plugins/behaviors.dll`，再把各自的 SHA-256 绑定到 `project.xgc`。执行原生行为需要可信构建给出的授权，项目自带哈希只校验文件身份。
- 两种构建都会优先读取已有的 `projects/XGame/project.xgc`，缺少时才用模板。再次运行 `-PrepareProject` 保留作者的清单修改并刷新插件与摘要。准备提交时，将清单改动同步到 `project.xgc.in`，保留 `@METADATA_SHA256@` 与 `@LIBRARY_SHA256@` 两处占位。生成的清单、DLL 和描述副本无需入库。
- 新增、移动或删除场景、脚本、资源和 `.meta` 时同步[发布文件清单](../../projects/XGame/files.txt)，每行一个项目相对路径。构建只复制列出的项目数据。更新模板后若本机已有 `project.xgc`，先核对并合并两份清单的改动。

### 2.2 调试构建

在仓库根目录执行以下命令。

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
- `xgc/target/release/` 下是 release 构建。核对行为前请从当前源码重建对应工具。

> **为什么强调 `--locked --offline` 与串行？** `--locked` 防止顺手升级依赖从而改变数值/格式行为；`--offline` 让验收可复现且不依赖网络。GPU 测试并行时会同时创建多个 headless 设备，本机实测会死锁，因此“串行测试”不是保守习惯而是硬约束。

---

## 3. 五分钟上手

```powershell
# 用 debug 二进制；先看格式说明与调度计划（不需要项目）
.\xgc\target\debug\xgc.exe schema
.\xgc\target\debug\xgc.exe plan

# 跑内置演示世界 60 帧（不需要项目与资产）
.\xgc\target\debug\xgc.exe run 60

# 已按 §2.1 准备源码项目，使用调试版 CLI 只读检查
.\xgc\target\debug\xgc.exe check projects\XGame
```

- `xgc schema` 将组件 schema 写到标准输出。2026-12-25 记录为 31 个内建类型，含末尾换行 81,618 字节。
- 用 `xgc plan` 查看[默认调度](reference.md)的系统、访问声明和执行顺序。刚体按会话重力和自身 `gravity_scale` 推进。要让箱子落在平台上，场景里需要有带碰撞体的平台。
- `--help` 不是已注册子命令：会打印“未知命令”与 usage 并以退出码 2 结束；该 usage 只列部分子命令。**不要用顶层 usage 判断能力边界**，以 [reference.md](reference.md) 的清单、各模块 usage 字符串和源码为准。无参调用同样打印 usage 并以退出码 2 结束。

---

## 4. `xgc check`：先体检，再谈运行

`xgc check` 是 XGC 的只读体检入口，也是迁移前后最常用的一条命令：

```powershell
# 源码工程先运行 §2.1 的 -PrepareProject，或直接检查发布副本
.\xgc\target\debug\xgc.exe check projects\XGame
.\xgc\target\debug\xgc.exe check projects\XGame\project.xgc
.\dist\XGC\xgc.exe check dist\XGC\projects\XGame
```

- 传入目录时，只要目录里有 `project.xgc` 就按原生格式检查；没有原生清单的旧项目按旧端格式检查。
- 检查内容（以 [CUTOVER.md](../CUTOVER.md)“项目只读检查”为准）：清单里的场景、原生预制体、父子关系、跨文件实体 ID、预制体来源、GUID 与项目相对路径引用、清单登记的输入映射；对引用的 Lua 脚本按解析后路径去重并编译。
- **只读**：不写场景、不补 `.meta`、不建锁文件。允许写盘的入口只有迁移、编辑器、Agent 的 `edit.apply` 与运行期存档；`xgc check` 与播放器都走只读入口（[CUTOVER.md](../CUTOVER.md)“事务回滚”与“项目只读检查”两节）。
- 原生 XGame 的检查输出为 `check: project=XGame scenes=4 entities=35 prefabs=1 scripts=8 assets=18 problems=0`，随后 `check: OK`，退出码 0。旧 RON 项目即使 `check` 通过，仍应使用 `migrate --dry-run` 核对原生行为映射，漏映射时该命令报告 `MIGRATE.PLUGIN_MAPPING_MISSING` 并以 2 退出。
- 用法错误和检查发现问题都可能返回 2。排查时查看诊断内容。

**常见问题**：缺资产、缺脚本、`guid://` 指向不存在的资产、`parent` 指向不存在的实体、重复 ID、`u64::MAX` 哨兵 ID、Windows 保留设备名或 `..` 越界路径、未列入 `build_order` 的场景（只提示，不算问题），都会在 `check` 里以 `问题代码 + 位置` 的形式列出。先修到 `problems=0` 再继续。

---

## 5. 编辑器（`xgc-editor`）

```powershell
# 调试版编辑器打开准备好的源码工程，授权本次 Play
$trust = (Get-Content -Raw -LiteralPath 'xgc\target\release\xgame-plugin-trust.txt').Trim()
.\xgc\target\debug\xgc-editor.exe projects\XGame --trust-native-plugin $trust

# 无头检查或单独生成编辑器界面截图
.\xgc\target\debug\xgc-editor.exe projects\XGame --headless
.\xgc\target\debug\xgc-editor.exe projects\XGame --ui-shot editor.png --ui-size 1440x900
```

- 可传项目目录、`project.xgc` 或单个世界 JSON。`--headless` 与 `--ui-shot` 互斥，`--ui-size` 需与 `--ui-shot` 配合。项目体检和类型目录分别使用 `xgc check` 和 `xgc schema`。
- 编辑器 Play 与独立播放器使用同一份[运行时调度](reference.md)，物理、角色和脚本按相同顺序执行。
- Inspector 由反射 schema 生成：字段边界、默认值、单位、步长、分组、只读标记来自组件声明，与 MCP 的 `engine.describe`、查询和命令计划同源。只读字段（例如动画转场运行态）只能看，不能通过面板写入。
- 编辑写盘走“项目锁 + 原文件备份 + 逐文件替换”的事务；中断后重新进入会先恢复未完成事务。跨文件写入失败（例如场景文件被占用）会回滚已写文件（[CUTOVER.md](../CUTOVER.md)“事务回滚”）。**取消登记的场景即使文件仍在，也会被作者入口拒绝**——删场景要走编辑器/Agent 的登记流程，不能只在磁盘上删文件。
- 原生插件：编辑入口**不装载 DLL**（只读插件文件，用来展示组件与执行打包/体检）；只有进入播放/预览/独立播放器/Agent 预览时才校验显式授权。授权参数是 `--trust-native-plugin <DLL SHA-256>:<元数据 SHA-256>`，两段都是小写十六进制，缺一不可；没有授权时预览原生行为会失败，而不是静默跳过组件。
- 在 Inspector 的字段右键菜单选 `Revert field` 即可还原单个字段。整树还原用 `edit.plan_prefab_revert`，将实例写回资产用 `edit.plan_prefab_apply`。两个计划均通过 `edit.apply` 提交。写回后另存场景草稿，见[写回与撤销范围](reference.md#将实例写回预制体资产)。

---

## 6. 独立游戏与播放器（`xgc-player`）

**先澄清一个容易踩的坑**：`xgc play` 是音频试听子命令（加载 WAV 播放），不是“启动游戏”；跑独立游戏用 `xgc-player`，或在打包后交给 `xgc run-cooked` / `xgc-player <cooked 目录>`。

```powershell
# 双击或运行发布启动器即可游玩
& '.\dist\XGC\Play-XGame.cmd'

# 在已准备的源码项目上跑 300 步，使用清单中的逻辑场景名
$trust = (Get-Content -Raw -LiteralPath 'xgc\target\release\xgame-plugin-trust.txt').Trim()
.\xgc\target\debug\xgc-player.exe projects\XGame 300 --scene Scenes/components.ron --trust-native-plugin $trust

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

以下示例使用 §2.1 准备好的源码工程。选择新的输出目录，整项目打包将收录原生插件。资产型 `cook` 与单世界打包不适用于含原生插件的 XGame。

```powershell
$cli = '.\xgc\target\debug\xgc.exe'
$trust = (Get-Content -Raw -LiteralPath 'xgc\target\release\xgame-plugin-trust.txt').Trim()
& $cli check projects\XGame
if ($LASTEXITCODE -ne 0) { throw '项目检查失败' }
& $cli pack projects\XGame tmp\xgc-xgame-package
if ($LASTEXITCODE -ne 0) { throw '项目打包失败' }
& $cli run-cooked tmp\xgc-xgame-package 300 --scene Scenes/components.ron --trust-native-plugin $trust
```

旧项目转换和 `--plugin-map` 的准备步骤见[迁移指南](migration-guide.md)。

完整子命令、参数和退出码见[参考手册](reference.md) §2。

### 7.2 MCP（`xgc mcp`）

```powershell
# stdio JSON-RPC 服务；一行一个 JSON 消息
$trust = (Get-Content -Raw -LiteralPath 'xgc\target\release\xgame-plugin-trust.txt').Trim()
.\xgc\target\debug\xgc.exe mcp --project projects\XGame --trust-native-plugin $trust
```

发送两条消息即可看到工具面（`params` 省略或传 `{}` 均可）：

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}
{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}
```

- `initialize` 的响应里 `serverInfo.name = "xgc"`、`serverInfo.version = "0.1.0"`（本轮实测）；协议标识 `xgc.agent/1` 出现在初始化结果的 `instructions` 中。协议版本协商支持 `2024-11-05` / `2025-03-26` / `2025-06-18`：客户端请求其中之一就原样回显，否则用 `2024-11-05`。
- 工具名和参数以 `tools/list` 为准，示例与对应的 JSON-RPC 方法见 [reference.md](reference.md) §3。
- 工具名规则：JSON-RPC 方法里的 `.` 换成 `_`（`world.get` → `world_get`）；`tools/call` 的 `name` 用下划线名，`arguments` 用方法输入 schema。所有工具调用都包在 `tools/call` 里，成功结果为 `isError: false` 的文本内容（JSON 字符串或“列/行/紧凑”文本），工具业务拒绝为 `isError: true`，而不是 JSON-RPC 错误。
- 本地 stdio 服务不监听网络、没有认证；能启动进程并由客户端的 `--project` 指定项目就是信任边界。带原生插件的项目做预览/运行类调用（如 `sim.run`）时同样需要 `--trust-native-plugin`；`edit.*`/读类工具不会因文件摘要匹配就获得执行 DLL 的权限（[CUTOVER.md](../CUTOVER.md)“项目声明与离线体检”）。
- 典型顺序：`world.load`（或启动时 `--project`）→ `world.query` / `world.get` → `edit.plan` → `edit.apply` → 需要时 `edit.revert` / `edit.undo` → `world.save`。无头回放用 `sim.run {record:true}` 拿 `trace_id`，再 `sim.replay` 或 `engine.replay`。工具契约与字段见 [reference.md](reference.md) §3。

---

## 8. 项目目录与格式版本

发布副本只需运行时文件。源码项目另有 §2.1 的模板与发布文件清单。

```text
dist/XGC/projects/XGame/
├── project.xgc                 # 项目清单，格式版本 4
├── scenes/                     # 世界文件，格式版本 7（JSON 包络）
│   ├── showcase.json
│   ├── character.json
│   ├── components.json
│   └── sandbox.json
├── Prefabs/Pillar.prefab.json  # 预制体，格式版本 9（+ .meta）
├── Scripts/*.lua               # 旧端脚本原样迁入（+ .meta）
├── Resources/                  # 模型 / 纹理 / 音频（+ .meta）
├── Plugins/                    # 原生行为：behaviors.json + behaviors.dll
├── input.ron                   # 输入映射
├── entity-id-map.json          # 旧 ID -> 新 ID 审计映射（格式 1）
└── .xgc-project.lock           # 写入协调锁（体检/播放只读，可不存在）
```

- `xgc check` 可预检旧 RON 工程，`xgc migrate` 负责一次性写入新目录。编辑器、播放器和打包器只接受当前原生格式。
- 清单里的 `scene_catalog`：`entry_scene` 是唯一启动来源，`build_order` 是关卡顺序（下标从 0 起，未配置即空，不退回 `entry_scene`），`files` 把旧 RON 逻辑路径映射到新 `scenes/*.json`。`scene_catalog.build_order` 与 `entry_scene` 都是 `project.xgc` v4 的必填内容。
- 旧场景与项目 RON 可以作为迁移输入。XGC 原生项目 `project.xgc` v1–v3 也由同一个 `migrate` 升级到 v4，版本差异见[迁移指南](migration-guide.md)。
- 为什么不保留运行时旧格式兼容：见 §10。

---

## 9. 示例、验收演练与打包

### 9.1 现成参考

- [验收参考集](../acceptance/README.md)包含 `trace.txt` 和第 1、150、200、300 帧的参考图。跨 GPU、驱动或字体环境时，应先按说明在独立目录重建同机参考。缺少匹配的指纹时，默认总差异仅作诊断，需要强制判定可加 `--strict-total`。
- **三关完整样例**：[xgc/acceptance/m2-course/README.md](../acceptance/m2-course/README.md)（“远岸接力”）：从迁出的 XGame 角色/HUD/音频生成三关独立项目，附 `verify.ps1`、`input.txt`（37,255 步输入记录）、`golden/` 参考与整包/窗口/无头两条路径；窗口回放约 10 分 21 秒。
- **原生行为迁移样例**：[xgc/examples/behaviors-plugin/README.md](../examples/behaviors-plugin/README.md)，演示旧 `Spinner` / `Bobber` 组件怎样经 `--plugin-map` 一次迁到原生行为，以及怎样准备 `plugin-map.json` 和授权哈希。
- **约束与实测**见[割接记录](../CUTOVER.md)，包括各轮 S1–S6 基线和复验条件。

### 9.2 验收演练的最小命令集

日常项目和整包对照可按 §6 和 §7.1 运行。若需重现旧版 Showcase 的视觉门禁，先从冻结版本提取只读迁移输入，再使用新路径生成世界。

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools/restore-migration-inputs.ps1
if ($LASTEXITCODE -ne 0) { throw '旧项目输入准备失败' }
$source = 'tmp\xgc-migration-inputs\XGame'
.\xgc\target\debug\xgc.exe migrate "$source\Scenes\showcase.ron" tmp\xshowcase.json
if ($LASTEXITCODE -ne 0) { throw '场景迁移失败' }
.\xgc\target\debug\xgc.exe gate tmp\xshowcase.json $source xgc\acceptance
```

`gate` 需要参考目录中的 `trace.txt` 与 `frame-<N>.png|ppm`。退出码 0 表示全过，1 表示比对未通过，2 表示参数、I/O、GPU 或参考集错误。三关样例先按[迁移指南](migration-guide.md) §1 生成 `$map`，再执行以下命令。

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

各轮测试数量只对当时的代码与执行范围有效。历史数据见[校准记录](../acceptance/calibration-20261225/README.md)。当前自动检查以 [CI 工作流](../../.github/workflows/xgc.yml)和实跑日志为准。修改本目录文档时另核对相对链接和命令。

### 9.4 打包与发布

播放器只加载[第 4 版包清单](reference.md#包清单摘要)。已有旧包时，请从源项目重新运行下列命令，选择一个新输出目录。保留原播放器和原包用于回滚。仅改版本号不能更新内容摘要。

- `xgc cook <项目根> <输出目录>` 复制运行时资产并写入 `cook.json`。单独的资产目录没有入口场景。XGame 含原生行为，请直接使用整项目 `pack`。
- `xgc pack <项目目录或 project.xgc> <输出目录>` 生成可运行包，包含 `Worlds/*.xgcb`、依赖资产、脚本、输入、清单与声明的原生插件。指定独立世界用 `xgc pack <世界.json> <项目根> <输出目录>`。升级播放器后，旧版二进制世界须从原生项目重新打包。
- 包内清单/哈希覆盖场景目录、ID 水位、输入、渲染、碰撞与文件表；完整性或授权失败退出 1，CLI 参数/场景/步数错误退出 2。**打包失败会保留上一次的输出**；重复打包时按“事务标记 / 正式输出 / previous”恢复，不能手动删同名目录绕过事务（[CUTOVER.md](../CUTOVER.md)“两个打包入口共用同一暂存与锁”与“原生行为整项目包”）。
- 原生行为包收录行为 DLL 与**原始**插件描述 JSON，二者哈希都进清单；运行整包时必须提供与清单一致的 `--trust-native-plugin` 哈希。构建/打包只读插件文件，不加载 DLL。
- 冻结时保留播放器、完整包和对应的签名。当前没有 `xgc freeze` 或 `xgc rollback` 命令。[LanternHarbor 演练](../acceptance/m6-real/README.md)记录了包的发布、回滚与中断恢复。生产发布和回滚范围见[割接记录](../CUTOVER.md)。

### 9.5 发布者签名

发布时先在受限目录中生成一次密钥。私钥是未加密的 [Ed25519 PKCS#8 v2 DER](https://docs.rs/ring/0.17.14/ring/signature/struct.Ed25519KeyPair.html)。私钥目录只允许签发账户访问，Windows 下文件继承目录权限。请将私钥保存在项目、包和版本库之外。下例假定工具已加入 PATH，密钥目录和签名目录已存在。

```powershell
xgc publisher-keygen D:\SigningKeys\publisher.pk8
xgc pack .\LanternHarbor .\release\package
xgc sign-package .\release\package D:\SigningKeys\publisher.pk8 .\release\harbor.sig
```

生成和签发成功均返回 `publisher=` 加 64 位十六进制公钥。两条命令都拒绝覆盖已有文件。将公钥通过独立可信渠道固定在启动配置中，分发包目录和同级签名文件。更新时使用新签名文件名。回滚时恢复对应的冻结包与签名，保留原先信任的公钥。

接收端将下例的 `$public` 设为已经核对过的公钥值，省略 `publisher=` 前缀。无需私钥。可用 `verify-package` 检查资产包或可运行包。游戏启动时仍需显式传入同一组选项。

```powershell
xgc verify-package .\package --publisher $public .\harbor.sig
xgc run-cooked .\package 60 --publisher $public .\harbor.sig
xgc-player .\package --publisher $public .\harbor.sig
```

指定 `--publisher` 后，缺少包清单、签名不符或任何登记文件损坏都会阻止启动。窗口、无头和回放使用同一次验签的清单与入口场景。未指定时，包仍做原有内容校验，不验证发布者。原生插件始终另需 `--trust-native-plugin`。签名允许重用已签发的冻结版本，版本选择由发布系统控制。[签名内容与文件格式](reference.md#包清单摘要)。

### 9.6 跨机器增量烹饪

接收机已有完整的 `v1` 包时，把其中的 `cook.json` 单独交给构建机。构建机只需要这份基包清单和新版源项目。为增量选择一个源目录之外、尚不存在的输出目录。

```powershell
xgc pack .\LanternHarbor .\delta --delta-from .\inbox\cook.json
```

资产包用 `xgc cook <项目根> <增量目录> --delta-from <基包清单>`，单世界用 `xgc pack <世界.json> <项目根> <增量目录> --delta-from <基包清单>`。基包和目标须同为资产包或同为可运行包。构建机仍解析依赖、计算文件摘要并回读生成的世界。只有接收机缺少的内容才写入增量目录。只改运行配置时可以没有 `blobs` 目录。

将整个增量目录复制到接收机。下例的 `v2.sig` 由发布端按[发布者签名](#95-发布者签名)对同一版本的**完整目标包**签发，`$public` 由接收机独立固定。增量本身不能启动。

```powershell
xgc apply-delta .\v1 .\delta .\v2 --publisher $public .\v2.sig
xgc run-cooked .\v2 60 --publisher $public .\v2.sig
```

另存到 `v2` 可保留 `v1` 供回滚。也可把输出指定为同一个 `v1` 目录进行原地更新，事先另存冻结包和签名。两种方式都需要暂存完整目标包的空间。基包不匹配、文件损坏或验签失败时不发布新版。未指定 `--publisher` 时只校验内容，跳过发布者身份验证。详见[增量格式](reference.md#增量传输目录)和[双端复验](../acceptance/m6-real/README.md#跨构建机增量复验)。

### 9.7 发布中断后离线恢复

若 `cook`、`pack` 或 `apply-delta` 在换包时被终止，暂停其他发布任务，保留输出目录和所有同级隐藏项。即使源项目和增量文件已经移走，也能对**原来的正式输出路径**执行恢复。不要传入 previous 或暂存路径。

例如原地从 v1 升到 v2 时，若正式目录消失或仍带空标记 `.xgc-pack-transaction`，使用已保存的 v1 签名。

```powershell
xgc recover-package .\live --publisher $public .\v1.sig
if ($LASTEXITCODE -ne 0) { throw '恢复失败，请保留现场' }
xgc run-cooked .\live 60 --publisher $public .\v1.sig
```

若新版已在正式目录就位且旁边还留有带标记的旧包，两条命令都改用 `v2.sig`。恢复命令会保留新版、回收旧包。若正式目录独自存在且无标记，命令只复核包，重复执行安全。签名必须对应留下的版本。未签名项目可省略 `--publisher`，此时只校验内容。

恢复成功后仍需保留独立的冻结包和签名，供业务回滚。校验失败时先保存两侧原件，按[恢复判据](reference.md#发布事务恢复)排查。不要手工补标记或把私有暂存目录当成正式包。

---

## 10. 设计取舍：为什么这样用

**如何处理旧工程？** 采用[一次性迁移](migration-guide.md)，将转换与运行分开。需要复核旧数据时从冻结版本提取只读输入，保留原始 GUID 和 ID 映射供核对。

**示例项目的资产从哪里来？** XGame 的资产跟随项目保存在 `Resources/`。清单中的 `content` 和 `search_paths` 决定引用解析位置，缺失资产会被报告。内置几何体不替代项目资源。

**为什么编辑器和播放器能复用物理回归？** [编辑器 Play](../crates/xgc-editor/src/play.rs) 和[独立播放器](../crates/xgc-player/src/lib.rs) 都由 [`ScriptedRunner`](../crates/xgc-host/src/lib.rs) 调用 `Simulation::advance_with`。固定步内的运动由 `xgc-sim` 统一处理。检查两端差异时，还要核对宿主传入的场景、输入与帧数。

**移动资产为什么要保留 `.meta`？** 场景通过 `guid://` 指向资产，保留 `.meta` 才能按原身份找到它。`xgc check` 只读，不修复或补写 GUID。路径查找和包内文件登记见[参考手册](reference.md) §4.3。

**为什么 `check` 和播放器只读、写入要持锁和事务？** 体检/播放可能被并行执行，也可能在用户编辑时跑；如果体检顺手补 `.meta` 或修场景，就会把“只读检查”变成隐藏写入，破坏热重载判据与证据可复现性。迁移写新目录、编辑器/Agent 写项目走同一把 `.xgc-project.lock`，跨文件写入先存原文和候选字节，失败逐文件回滚；这保证“取消登记的场景不会被旧快照写回”且中断后能恢复（[CUTOVER.md](../CUTOVER.md)“事务回滚”）。

**为什么原生插件要显式授权，且按“DLL 哈希 + 描述哈希”两段？** 插件是任意本机代码，不能因为“项目文件里写了它”就在打开项目/体检/打包时执行；把 DLL 与元数据分别钉哈希，可以让同一个 DLL 配不同组件描述时被区分开，也防止替换描述来篡改组件字段而复用已授权 DLL。`--trust-native-plugin` 只授权本次启动，不是安装信任。

**为什么证据强调“同机、串行、可复现”？** 截图有 GPU/驱动/字体差异；并发测试会抢 GPU 设备；渲染与物理默认走确定性路径（固定采样盘、无随机数、固定种子）。所以参考图要同机重生成、门禁要 `RUST_TEST_THREADS=1`、测试/验收要记录产物哈希，而不是拿别机截图做“像不像”的判断。

---

## 11. 常见错误与排查

| 现象 / 错误 | 退出码 | 原因与处理 |
|---|---|---|
| `migrate` 报 `MIGRATE.PLUGIN_MAPPING_MISSING`，如 `Scenes/components.ron:2` 的 `Spinner`、`:3` 的 `Bobber` | 2 | 旧项目有原生行为组件但没给 `--plugin-map`（或映射缺项）。按 [behaviors 样例](../examples/behaviors-plugin/README.md) 准备 `plugin-map.json`，核对每个组件、字段映射与 DLL/描述 SHA-256。**失败时不会创建目标目录，也不会写半个项目。** |
| `xgc check` 报 `problems=N`、`check: 未通过` | 2 | 按问题代码修复引用和不安全路径。迁移旧工程时另跑 `migrate --dry-run` 查插件映射。 |
| 顶层 `xgc --help` 找不到 `mcp`/`cook`/`pack` 等 | 2（help 本身） | 顶层 usage 只列部分命令。用源码/参考表里的命令；help 退出码 2 是既定行为。 |
| `--trust-native-plugin` 报错“需要打开项目或登记场景” / 摘要必须是小写十六进制 | 1 或 2 | 该参数必须与 `--project`/项目/世界一起用；哈希为 64 位小写十六进制，格式 `<DLL SHA-256>:<描述 SHA-256>`。 |
| 播放器/编辑器启动后原生组件不生效或报授权失败 | 1 | 检查插件哈希是否与项目清单 `native_plugins` 一致；打包后检查包内清单；没有授权时引擎不会偷偷加载 DLL。 |
| 旧项目 `check` 报缺资产/脚本/预制体 | 2 | 资产要随旧项目目录完整存在；`search_paths` 只是读取兜底根，不代替文件；迁移会按引用复制并生成 `.meta`。 |
| `migrate` 目标已存在 / 重复升级 | 2（CUTOVER 记录） | 迁移/升级写**新目录**，不要指向已有项目；换目录重跑，不要手工清目标。原生项目重复升级被拒，旧项目同理先换空目标。 |
| `gate` 图像差异突然升高 | 1 | 核对 GPU、驱动、字体和参考图来源。检查 `trace.txt` 中的帧号从 0 连续，确认参考目录非空。 |
| 打包失败/上次输出被保留 | 1 或 2 | 完整性/授权失败是 1，参数/场景/步数错误是 2；旧输出保留是设计行为。检查包内文件表与哈希，不要手工删除被标记的 previous 目录。 |
| 脚本编译/语法错误 | 2 | `xgc script-check <脚本.lua>` 用与运行时相同的编译器检查；`check` 也会去重编译被引用的脚本。 |
| 测试卡死或 GPU 相关失败 | — | 先设 `RUST_TEST_THREADS=1` 重跑；确认没有别的 GPU 进程/测试并行占设备；跨机器截图差异不能当回归。 |
| 文档门禁或反兼容门禁失败 | 1 | 从仓库根重跑 `tools/check-docs.ps1 -Enforce` / `tools/check-no-compat.ps1 -Enforce`；后者基线只许降，新增命中必须解释或删除。 |

MCP 侧的错误语义不同：JSON-RPC 层错误（`-32700` 解析、`-32601` 方法不存在、`-32602` 参数/工具名/业务拒绝）与工具结果里的 `isError: true` 要分开看；详见 [reference.md](reference.md) §3。

---

## 12. 已知限制与未完成项（不要当成已完成）

- XGC 是当前构建和项目入口。生产发布、回滚和分档性能验收分别以[割接记录](../CUTOVER.md)中的证据为准。
- **性能**：分档性能预算仍有未达项。S1 200k GPU、S2 中场景、S3 姿态与 GPU、S5 稳定性及跨档窗口门槛仍以 [CUTOVER.md](../CUTOVER.md) 为准。S4 10,000 实体批脚本已通过五个独立 Release 进程，脚本阶段 p99 为 0.225–0.263 ms，宿主固定步 p99 为 0.258–0.287 ms，首步加载低于 200 ms。基础计量（M0）四项达标。
- 结构性 Apply 每次可新增一个叶节点或挂载一棵完整实例树。变体只写本层，操作方法和冲突处理见[资产写回](reference.md#将实例写回预制体资产)。
- 自定义着色器、材质和 Rust 行为需要按 XGC 的模型复核或重写。功能与时序差异见[迁移指南](migration-guide.md)。
- 复核当前构建时运行 `tools/list`、`plan`、`schema` 与全量测试。历史记录中的数量仅用于对应版本。
- **证据目录**：`acceptance/` 的 `env.json`/`showcase.json` 不在当前提交里；`m1/`、`m6-real/`、`real-project/` 已作为 2026-12-17/18 收口证据提交（旧参考集仍缺同机 `env.json`）；三关回放重跑耗时较长且需要图形桌面与音频设备。
- **覆盖度**：本指南不逐条展开 182 个脚本 API、全部 MCP 字段矩阵和 S1–S6 性能数字；这些分别以 [reference.md](reference.md) 的指针、源码/实测与 CUTOVER 为准。未在本轮实测的命令参数与分支已在文中标注“以源码/usage 为准”或“待验收”。
