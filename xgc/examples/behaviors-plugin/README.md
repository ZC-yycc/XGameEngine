# XGame 原生行为插件

[XGame](../../../projects/XGame/) 的 Spinner 和 Bobber 使用本目录的 Windows MSVC Rust DLL，通过 `xgc_plugin_descriptor_v1` 导出。[插件描述](plugin.json)声明组件 ID、字段顺序、默认值和钩子访问范围。[构建脚本](build.rs)由此生成 DLL 内的回调号、字段槽、钩子掩码与描述摘要。编辑和体检无需执行 DLL。

## 原生标量方法

插件描述中的 `methods` 为可选列表。每个方法用插件内唯一的 `callback_id`，声明方法名和按顺序排列的参数名。类型均为有限的 f32，参数和组件字段合计最多 16 个。示例 `behaviors.spinner.rotation_step(seconds)` 返回当前转速在指定秒数内转过的角度。

显式授信后的宿主通过 `NativePlugins::invoke` 传入世界、实体、组件名、方法名和参数切片。V1 的 `HOOK_METHOD` 使用同一 ABI 入口，fields 按作者字段再接参数的顺序排列，输出 state 为四个小端字节。只允许只读标量计算，不共享实例状态，不允许写变换或日志。普通组件发现不会加载库。修改插件描述后需重新生成 DLL、清单和授权摘要。

## 构建与回放

在仓库根目录执行以下命令。项目初始化过程见[一键构建与示例工程](../../docs/user-guide.md#21-一键构建与示例工程)。

```powershell
& '.\一键构建.cmd' -PrepareProject
if ($LASTEXITCODE) { throw '行为插件构建失败' }
$trust = (Get-Content -Raw 'xgc/target/release/xgame-plugin-trust.txt').Trim()
$project = 'projects/XGame'
$dll = "$project/Plugins/behaviors.dll"
$metadata = "$project/Plugins/behaviors.json"
$expected = $trust.Split(':')[0]
cargo run --manifest-path xgc/examples/behaviors-plugin/Cargo.toml --example replay --locked -- "$dll" "$metadata" "$expected"
if ($LASTEXITCODE) { throw '行为回放失败' }
```

[回放程序](examples/replay.rs)将本次可信构建的 DLL 摘要传给宿主，宿主还会核对 DLL 声明的描述摘要。不要从待验证的项目或包推导授权。以下命令使用已完成[调试构建](../../docs/user-guide.md#22-调试构建)的工具和同一份源码项目授权。

```powershell
& xgc/target/debug/xgc.exe check $project
if ($LASTEXITCODE) { throw '项目检查失败' }
& xgc/target/debug/xgc-player.exe $project 300 --scene scenes/components.json --trust-native-plugin $trust
```

## 编辑器播放

```powershell
& xgc/target/debug/xgc-editor.exe "$project/scenes/components.json" --trust-native-plugin $trust
```

`Play` 在草稿的副本中运行。停止或关闭窗口时会销毁播放实例，编辑草稿保持不变。授权仅对该进程有效。省略授权依然可以编辑组件，开始播放时会报告缺少授权。

## Agent 预览与回放

```powershell
& xgc/target/debug/xgc.exe mcp --project $project --trust-native-plugin $trust
```

在同一 MCP 连接上按顺序调用下列工具。将 `<项目>` 换成项目绝对路径，回放时使用 `sim_run` 实际返回的 `trace_id`。JSON-RPC 的 `serve` 入口提供对应的 `world.load`、`sim.run`、`sim.replay` 方法。

```text
world_load  {"path":"<项目>/scenes/components.json"}
sim_run     {"project":"<项目>","frames":300,"record":true}
sim_replay  {"trace_id":"tr-0"}
```

预览从当前登记场景的草稿副本起跑。恢复快照后需要重新加载登记场景才能执行原生行为。回放使用记录中的起点和插件声明。

## 行为检查点

[固定步姿态基准](fixtures/poses.rs)按 60 Hz 从步号直接计算预期值。Spinner 以每秒 75 度绕局部 Y 轴旋转，比较四元数时允许同姿态反号。Bobber 从 2 米的世界高度起步，以 0.5 Hz 和 0.6 米的振幅上下浮动，世界 X/Z 坐标保持不变。

回放程序在第 1、30、60、90、120、150、300 步检查姿态，两次执行的全部 301 个世界摘要必须一致。另测未启用行为、负转速、混合轴、字段覆盖、挂载与销毁。[Lua 夹具](fixtures/host-order.lua)验证脚本先提交，再由 Bobber 在带旋转和非均匀缩放的两级父链上读写世界坐标。
