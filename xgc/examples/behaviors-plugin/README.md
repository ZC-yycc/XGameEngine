# XGame 原生行为插件

[XGame](../../../projects/XGame/) 的 Spinner 和 Bobber 使用本目录的 Windows MSVC Rust DLL，通过 `xgc_plugin_descriptor_v1` 导出。日常使用按[一键构建与示例工程](../../docs/user-guide.md#21-一键构建与示例工程)操作。`.\一键构建.cmd -PrepareProject` 生成可编辑的源码工程和本次构建的授权值，默认构建则生成完整的 `dist/XGC`。

以下命令用于单独开发插件、重现旧数据迁移和验证回放。无头回放使用 XGC 共用固定步宿主 `ScriptedRunner`，无需渲染器或 GPU。[编辑器播放](#编辑器播放)、播放器和 [Agent 预览](#agent-预览与回放)执行原生行为时都需要可信构建的授权。

[作者描述](plugin.json)是组件 ID、字段顺序、默认值和钩子访问声明的唯一来源。[构建脚本](build.rs)用共用描述解析器和 SHA-256 生成 DLL 内的回调号、字段槽、钩子掩码和描述摘要。宿主用同一份原始字节注册项目组件，读取 World 列，验证 ABI 输出再提交变换。摘要只复核文件身份，不能为未知 DLL 授权。

## 构建与回放

在仓库根目录用 Windows MSVC Cargo 执行。只选择本机可信构建产物，把预期 DLL 摘要留在构建收据里，再让回放器校验待装载副本。宿主仅从系统目录搜索依赖，进程结束前不卸载 DLL。

```powershell
$sample = 'xgc/examples/behaviors-plugin'
cargo build --manifest-path "$sample/Cargo.toml" --release --locked --offline --jobs 1
if ($LASTEXITCODE -ne 0) { throw 'BehaviorsDemo 构建失败' }
$built = "$sample/target/release/xgc_behaviors_demo.dll"
$receipt = "$sample/target/behaviors-demo.sha256"
(Get-FileHash -Algorithm SHA256 -LiteralPath $built).Hash | Set-Content -Encoding Ascii -LiteralPath $receipt
$dll = "$sample/target/xgc_behaviors_demo.dll"
Copy-Item -LiteralPath $built -Destination $dll
$expected = (Get-Content -Raw -LiteralPath $receipt).Trim()
cargo run --manifest-path "$sample/Cargo.toml" --example replay --release --locked --offline --jobs 1 -- "$dll" "$sample/plugin.json" "$expected"
```

## 迁移 XGame 项目

本节只用于复现冻结版本的转换。仓库里的 `projects/XGame` 已是原生项目。使用上面构建且可信的 `$built`，在仓库根执行。先从 `xgame-freeze-2026-12-28` 提取迁移输入，缺少冻结提交时见[迁移指南](../../docs/migration-guide.md#提取冻结版本的-xgame-输入)。准备脚本将[旧名和字段对应关系](migration-components.json)、原始描述和 DLL 摘要绑定在一起，准备过程中不加载 DLL。每个输出目录都应为新路径。

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools/restore-migration-inputs.ps1
if ($LASTEXITCODE -ne 0) { throw '冻结输入校验失败' }
$source = 'tmp/xgc-migration-inputs/XGame'
cargo build --manifest-path xgc/Cargo.toml --locked --offline --jobs 1 -p xgc-cli -p xgc-player
if ($LASTEXITCODE -ne 0) { throw 'XGC 工具构建失败' }
$mapDir = 'tmp/xgc-behaviors-map'
$project = 'tmp/xgc-project'
$map = & "$sample/prepare-migration.ps1" -Dll $built -OutDir $mapDir
$cli = 'xgc/target/debug/xgc.exe'
& $cli migrate $source $project --plugin-map $map --dry-run
if ($LASTEXITCODE -ne 0) { throw '预检失败' }
& $cli migrate $source $project --plugin-map $map
if ($LASTEXITCODE -ne 0) { throw '迁移失败' }
& $cli check $project
if ($LASTEXITCODE -ne 0) { throw '项目检查失败' }
$dllHash = (Get-FileHash -LiteralPath $built).Hash.ToLowerInvariant()
$metadataHash = (Get-FileHash -LiteralPath "$sample/plugin.json").Hash.ToLowerInvariant()
$trust = "${dllHash}:$metadataHash"
& xgc/target/debug/xgc-player.exe $project 300 --scene Scenes/components.ron --trust-native-plugin $trust
if ($LASTEXITCODE -ne 0) { throw '项目回放失败' }

$package = 'tmp/xgc-behaviors-package'
& $cli pack $project $package
if ($LASTEXITCODE -ne 0) { throw '项目打包失败' }
& $cli run-cooked $package 300 --scene Scenes/components.ron --trust-native-plugin $trust
if ($LASTEXITCODE -ne 0) { throw '整包回放失败' }
& xgc/target/debug/xgc-player.exe $package --scene Scenes/components.ron --trust-native-plugin $trust
```

省略播放器帧数会打开窗口。游戏包不再需要源项目，但必须用可信构建产物的两个摘要授权，不从游戏包获取授权值。每个插件传入一次 `--trust-native-plugin`。只有整项目 `pack` 收录插件，资产型 `cook` 和单世界 `pack` 不支持带原生插件的项目。

`Scenes/components.ron` 是保留的逻辑场景名，对应原生世界 `scenes/components.json`。同一个映射也可升级带旧行为记录的原生项目。将 `$source` 换成该工程目录，输出仍为全新目录。

## 编辑器播放

用同一个 `$trust` 打开登记的 BehaviorsDemo 世界。授权只对本次编辑器进程的 `Play` 生效，不写回磁盘。不给授权仍可编辑项目组件，尝试 `Play` 时会在编辑态报告缺少授权。

```powershell
cargo build --manifest-path xgc/Cargo.toml --locked --offline --jobs 1 -p xgc-editor
& xgc/target/debug/xgc-editor.exe "$project/scenes/components.json" --trust-native-plugin $trust
```

核对编辑器与播放器的逐步状态时，使用下文独立迁出的 `$behaviorsProject`，而不是整个 XGame。为 `$playerOutput` 和 `$editorShotDir` 指定两个新目录。在仓库根目录运行以下命令，用一行 `frames 300` 记录无按键回放，先生成 Player 的 `trace.txt`，再验证编辑器控件、无头对表和三档 GPU 面板。

```powershell
$env:RUST_TEST_THREADS = '1'
$inputFile = 'tmp/xgc-behaviors-editor-input.txt'
'frames 300' | Set-Content -Encoding Ascii -LiteralPath $inputFile
& xgc/target/debug/xgc-player.exe $behaviorsProject 300 --replay $inputFile $playerOutput --trust-native-plugin $trust
if ($LASTEXITCODE -ne 0) { throw 'Player 参考回放失败' }
$env:XGC_EDITOR_PLUGIN_TRUST = $trust
$env:XGC_EDITOR_PLUGIN_SAMPLE = (Resolve-Path $behaviorsProject).Path
$env:XGC_EDITOR_PLUGIN_TRACE = (Resolve-Path "$playerOutput/trace.txt").Path
$env:XGC_EDITOR_PLUGIN_SHOTS = (New-Item -ItemType Directory -Path $editorShotDir).FullName
cargo test --manifest-path xgc/Cargo.toml --locked --offline -p xgc-editor --lib native_plugin_editor_play_matches_player -- --ignored --nocapture
if ($LASTEXITCODE -ne 0) { throw 'Editor Play 对表失败' }
cargo test --manifest-path xgc/Cargo.toml --locked --offline -p xgc-editor --lib native_plugin_editor_play_panel_screenshots -- --ignored --nocapture
if ($LASTEXITCODE -ne 0) { throw 'Editor Play 面板截图失败' }
```

Stop 和正常关窗都在最后的播放世界中销毁原生实例，不写回草稿。坏关、成功重开和真实窗口的额外回执见[编辑器播放割接记录](../../CUTOVER.md#编辑器播放原生行为)。

## Agent 预览与回放

Windows 上将 `mcp` 或 `serve` 作为 stdio 服务启动。`--project` 与 `$trust` 由启动者提供，可为项目中的每个插件各传一组摘要。项目清单和 RPC 请求都不授予执行权，打开编辑场景仍不装载 DLL。

```powershell
& xgc/target/debug/xgc.exe mcp --project $project --trust-native-plugin $trust
```

在同一 MCP 连接上，按以下顺序调用工具。用实际绝对路径替换 `<项目>`，回放使用 `sim_run` 返回的 `trace_id`。JSON-RPC `serve` 使用对应的 `world.load`、`sim.run`、`sim.replay` 方法，参数和结果不变。

```text
world_load  {"path":"<项目>/scenes/components.json"}
sim_run     {"project":"<项目>","frames":300,"record":true}
sim_replay  {"trace_id":"tr-0"}
```

预览从当前登记场景的编辑草稿副本起跑。恢复的快照可以继续编辑，但要重新加载登记场景才能执行原生行为。回放用记录中的起点和插件声明，当前编辑场景不会影响已有记录。加载、预览、回放和拒绝路径的实测见[割接记录](../../CUTOVER.md#agent-预览与回放原生行为)。

## 行为检查点

[旧引擎检查点](fixtures/old-checkpoints.json)来自使用同构建旧 DLL 的实际 `--headless --frames N --dump-scene`，输入入口来自旧项目的 `Scenes/components.ron`。回放比较固定步 1、30、60、90、120、150、300 的 Spinner 局部 YXZ 四元数（允许同姿态反号）和 Bobber 世界位置，两次比较全部 301 个世界摘要，并确认未启用原生行为时 Spinner 不转。

扩展回放覆盖负转速与混合轴姿态、Bobber 保留世界 X/Z、增添无关组件不重启、同一事务拆除并重挂载后重取初始高度，以及宿主退出时只销毁一次。[Lua 夹具](fixtures/host-order.lua)验证同一帧的 `start`、`update` 和 `fixed_update` 先提交，再由真实 Bobber 在带旋转和非均匀缩放的两级父链上读写世界位置。项目装载授权、迁移映射和游戏包验收见[割接记录](../../CUTOVER.md)。

## 同机画面对照

从[冻结版输入](#迁移-xgame-项目)的 `$source` 复制 `Scenes/components.ron`、`Scripts/Components/Spinner.lua` 和其 `.meta`、`input.ron` 及 `project.ron`，保留相对路径。清单名称改为 `BehaviorsDemo`，入口和构建顺序只登记 `Scenes/components.ron`，其余设置不变。按清单创建内容目录，把与旧编辑器同一构建的可信 `xgame_project.dll` 放进 `Plugins/`。

在验收机用可信冻版旧编辑器，对这份独立 `BehaviorsDemo` 旧项目运行无输入的 `--headless --frames N --report frame-N.json --dump-scene frame-N.ron --shot-size 1280x720 --screenshot frame-N.png`，`N` 取 1、30、60、90、120、150、300。末尾传旧项目路径。不传相机覆盖，七次都须确认 stderr 显示加载了这份旧项目的 `Plugins/xgame_project.dll`，并从快照确认 Spinner 与 Bobber 实际更新。不要用旧项目未加载插件的截图或玩家窗口的固定机位。保留报告和图片，换验收机或驱动后重新抓取。

用上面的 `--plugin-map` **独立迁移旧样例目录**，不要传整个 XGame。原生样例先 `check`，再用 `pack` 生成包。以下测试会从生产播放器的启动入口步进，再用与旧端同口径的自动取景，验证同一实际 GPU 指纹、60 Hz 步长、七张截图和独立样例的终态。`$trust` 仍取自可信原始构建收据，不能从待测项目或包提取。在仓库根目录运行：

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_PLAYER_PLUGIN_OLD_REFERENCE = (Resolve-Path $oldShotDir).Path
$env:XGC_PLAYER_PLUGIN_TRUST = $trust
foreach ($path in @($behaviorsProject, $behaviorsPackage)) {
    $env:XGC_PLAYER_PLUGIN_PROJECT = (Resolve-Path $path).Path
    $env:XGC_PLAYER_PLUGIN_EVIDENCE = (New-Item -ItemType Directory -Path "$path-visual").FullName
    cargo test --manifest-path xgc/Cargo.toml --locked --offline -p xgc-player --lib actual_behaviors_old_visual_evidence -- --ignored --nocapture
    if ($LASTEXITCODE -ne 0) { throw 'BehaviorsDemo 同机画面对照未通过' }
}
```

输出 `visual.tsv`、`env.json` 和七张 PNG。总差异不超过 2%，其中全部结构性不超过 0.1%、内部结构性不超过 0.01%。两次 XGC 输出还应逐字节相同。旧端原始报告、前后对照与实测结果见[样例割接记录](../../CUTOVER.md#behaviorsdemo-同机画面对照)。
