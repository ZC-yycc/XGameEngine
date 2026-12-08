# BehaviorsDemo 原生插件样例

这是一个独立构建的 Windows MSVC Rust DLL。它用 `xgc_plugin_descriptor_v1` 导出 Spinner 和 Bobber，对照旧引擎的 `BehaviorsDemo`。回放使用 XGC 共用固定步宿主 `ScriptedRunner`，不需要渲染器或 GPU。Windows 原生项目和游戏包都需要[启动者显式授权](../../CUTOVER.md#带原生行为的整项目游戏包)。编辑器 Play 和 Agent 预览尚不运行原生插件。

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

使用上面已构建且受信的 `$built`，在仓库根目录执行。映射准备脚本将 [旧名和字段对应关系](migration-components.json)、原始描述和 DLL 摘要绑定在一起，只复制和计算摘要，不加载 DLL。为每个输出指定尚不存在的目录。

```powershell
cargo build --manifest-path xgc/Cargo.toml --locked --offline --jobs 1 -p xgc-cli -p xgc-player
$mapDir = 'tmp/xgc-behaviors-map'
$project = 'tmp/xgc-project'
$map = & "$sample/prepare-migration.ps1" -Dll $built -OutDir $mapDir
$cli = 'xgc/target/debug/xgc.exe'
& $cli migrate projects/XGame $project --plugin-map $map --dry-run
& $cli migrate projects/XGame $project --plugin-map $map
& $cli check $project
$dllHash = (Get-FileHash -LiteralPath $built).Hash.ToLowerInvariant()
$metadataHash = (Get-FileHash -LiteralPath "$sample/plugin.json").Hash.ToLowerInvariant()
$trust = "${dllHash}:$metadataHash"
& xgc/target/debug/xgc-player.exe $project 300 --scene Scenes/components.ron --trust-native-plugin $trust

$package = 'tmp/xgc-behaviors-package'
& $cli pack $project $package
& $cli run-cooked $package 300 --scene Scenes/components.ron --trust-native-plugin $trust
& xgc/target/debug/xgc-player.exe $package --scene Scenes/components.ron --trust-native-plugin $trust
```

省略播放器帧数会打开窗口。游戏包不再需要源项目，但必须用可信构建产物的两个摘要授权，不从游戏包获取授权值。每个插件传入一次 `--trust-native-plugin`。只有整项目 `pack` 收录插件，资产型 `cook` 和单世界 `pack` 不支持带原生插件的项目。

同一个映射也可升级带旧行为记录的原生项目。用旧原生项目目录替换 `projects/XGame`，输出仍为全新目录。

## 行为检查点

[旧引擎检查点](fixtures/old-checkpoints.json)来自使用同构建旧 DLL 的实际 `--headless --frames N --dump-scene`，输入入口来自旧项目的 `Scenes/components.ron`。回放比较固定步 1、30、60、90、120、150、300 的 Spinner 局部 YXZ 四元数（允许同姿态反号）和 Bobber 世界位置，两次比较全部 301 个世界摘要，并确认未启用原生行为时 Spinner 不转。

扩展回放覆盖负转速与混合轴姿态、Bobber 保留世界 X/Z、增添无关组件不重启、同一事务拆除并重挂载后重取初始高度，以及宿主退出时只销毁一次。[Lua 夹具](fixtures/host-order.lua)验证同一帧的 `start`、`update` 和 `fixed_update` 先提交，再由真实 Bobber 在带旋转和非均匀缩放的两级父链上读写世界位置。项目装载授权、迁移映射和游戏包验收见[割接记录](../../CUTOVER.md)。
