# 远岸接力

从 XGame 的原生迁出物生成三关独立项目。角色控制器沿用迁出的 Lua，HUD 沿用迁出的图层，过关播放迁出的 Beep。生成器使用 XGC 的组件构造与存储 API 写入新目录。

- 潮汐栈道用 WASD 沿折返栈道依次经过 13 座潮标。通过出口后按 Enter 继续。
- 云桥峡谷在橙色起跳线前沿 W 前进，配合 Space 跳过 15 处断桥。通过出口后按 Enter 继续。
- 中继站按 HUD 的方向和距离找到亮起的终端。靠近后按 Enter 接通，共八处。沿导线走到出口，即可看到全线通电画面。

前两关用 WASD 移动、Space 跳跃。任何关卡都能在完成前按 R 回到最近的检查点，坠落也会自动返回。

## 生成与游玩

从仓库根目录用 Windows MSVC Cargo 构建。先按 [BehaviorsDemo 样例](../../examples/behaviors-plugin/README.md#迁移-xgame-项目) 准备映射，保留 `$map` 指向输出的 `plugin-map.json`。接力仅提取角色、HUD 和相关资产，不复制或加载行为 DLL。以下命令写入新的 `tmp` 子目录。

```powershell
cargo build --manifest-path xgc/Cargo.toml --locked --offline -p xgc-cli -p xgc-player
cargo build --manifest-path xgc/Cargo.toml --locked --offline -p xgc-cli --example m2_course
powershell -NoProfile -ExecutionPolicy Bypass -File tools/restore-migration-inputs.ps1
.\xgc\target\debug\xgc.exe migrate tmp/xgc-migration-inputs/XGame tmp/xgc-m2-migrated --plugin-map $map
.\xgc\target\debug\examples\m2_course.exe tmp/xgc-m2-migrated tmp/xgc-m2-course
.\xgc\target\debug\xgc.exe check tmp/xgc-m2-course
.\xgc\target\debug\xgc-player.exe tmp/xgc-m2-course
```

加 `--scene skybridge` 或 `--scene relay-yard` 可以直接进入指定关卡。打包时运行 `xgc pack tmp/xgc-m2-course tmp/xgc-m2-package`，把播放器路径参数换成 `tmp/xgc-m2-package` 即可玩整包。

## 重跑验收

在有图形桌面和活动音频设备的 Windows 机器上，从仓库根目录执行。

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File xgc/acceptance/m2-course/verify.ps1 -OutDir tmp/xgc-m2-recheck -PluginMap $map
```

脚本重新迁移、生成、体检和打包，串行运行两个无头入口和两个窗口入口。原生运行后移走迁出物与三关工程，再用整包跑同一路线。每次窗口回放约 10 分 21 秒。`-CompareOnly` 可对现有取证目录重跑比对。实测数据见 [割接验收记录](../../CUTOVER.md#十分钟三关回放)。

[输入记录](input.txt)首个有效行是 `frames 37255`，后续每行是 `<从 1 起的固定步> <键名> <down|up>`，允许 `#` 注释。同一步的边沿按文件顺序送入标准键盘桥。播放器用 `--replay <输入文件> <新证据目录>` 读取记录，加位置参数 `37255` 走无头入口，加 `--capture 1222,11795,12308,22595,23808,37255` 输出指定步的游戏视口和 HUD 文本。无头回放只在指定截图步绘制。三关使用固定曝光并关闭 TAA，窗口和无头可以在同一固定步对比像素。

[参考目录](golden/)保存整条轨迹的 SHA-256、有序路标、终态、六张视口图及对应 HUD 文本。严格图像比对使用 `gpu.txt` 对应的适配器、驱动和本机字体。轨迹包含每步的场景、世界哈希和软件混音的样本数与哈希，窗口日志还记录实际运行时长、视口绘制次数和音频设备状态。

## 2026-12-21 回放复验

在 `29c5567` 重新构建并迁移，原生、整包的无头和实窗四次回放均匹配原有参考。每路走完 37,255 步、45 个有序路标，六帧 PNG 与 HUD 全部相符，终态为 `91ecc2a55404b1c3`。两次实窗分别为 626.967 秒和 622.440 秒，均报告 `audio_active=true`。每路软件混音共 29,804,000 个样本，其中 153 步有 120,948 个非零样本。此项验证播放器启用音频设备和逐步混音结果，不测扬声器声压或 S1 性能。构建摘要和逐路结果见[回放记录](replay-20261221.json)。
