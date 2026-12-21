# M6 三个迁移示例的实窗与整包复验

复用 2026-12-18 从 `projects/XGame` 分别迁出的 SampleScene、CharacterDemo 和 BehaviorsDemo。每个示例执行四个真实播放器入口（原生无头 GPU、原生窗口、整包无头 GPU、整包窗口）。由同一固定步输入录制驱动，逐帧世界及 PCM 轨迹与既有 CPU 参考逐字节比较，再比较各入口采样 PNG、HUD 文本和 GPU 指纹。

## 2026-12-21 基线复验

RTX 2060 / Vulkan / 610.88，实际运行 12/12 次均通过。此次首先复跑 12-18 留存的播放器（二进制 SHA-256 `ceeb92bda0d781f358c82e7e5f03b0bab2b15521564c2eabf60972c5ec7e4b35`），用于验证复跑工具和同机的既有基线。

| 示例 | 固定步 | 原生窗口（秒 / 绘制帧） | 整包窗口（秒 / 绘制帧） | 采样图 |
|---|---:|---:|---:|---|
| SampleScene | 300 | 7.201 / 229 | 6.732 / 231 | [第 300 步](evidence/SampleScene-300.png) |
| CharacterDemo | 264 | 6.334 / 275 | 5.961 / 274 | [第 105 步](evidence/CharacterDemo-105.png) |
| BehaviorsDemo | 300 | 6.952 / 307 | 6.949 / 309 | [第 300 步](evidence/BehaviorsDemo-300.png) |

SampleScene 的两个窗口均报告 `audio_active=true`。CharacterDemo 的两个窗口均记录进入和离开触发区。后两个示例窗口的音频设备标志为 `false`。完整逐帧轨迹、13 个采样步的四入口 PNG/HUD 摘要及窗口计时见 [基线回执](evidence/baseline-receipt.json)，原受测器日志为同目录的 `*-window.log`。

## 当前源码复验

预取和阴影实例缓冲修复后的播放器 SHA-256 `75ea213ea506791d089dd1ec97fb6a828577de966f4e6386e2332d8788286f33`，同一输入与 GPU 上十二次入口均通过。每个入口的轨迹、GPU 指纹、13 个采样步的 PNG 和 HUD 摘要与上面的基线逐字节一致，代表截图直接复用。

| 示例 | 原生窗口（秒 / 绘制帧） | 整包窗口（秒 / 绘制帧） | 两窗口音频设备启用 |
|---|---:|---:|---|
| SampleScene | 37.989 / 160 | 9.365 / 132 | 是 |
| CharacterDemo | 9.694 / 268 | 11.240 / 271 | 否 |
| BehaviorsDemo | 8.706 / 304 | 7.364 / 310 | 否 |

本轮窗口同时运行于全量测试构建期间，墙钟仅供功能回放时长核验。SampleScene 仍在两个窗口启用真实音频设备，三个示例的全步 PCM 轨迹均与 CPU 基准一致。完整 [当前源码回执](evidence/final-receipt.json) 及 `*-window-final.log` 记录了每次运行。

## 复跑

准备一个此前按独立示例迁移、`check`、`pack` 及 CPU 回放流程生成的目录。每个示例的项目、包和 CPU 轨迹分别命名为 `<示例>-native/`、`<示例>-cooked/` 和 `<示例>-native-cpu/trace.txt`。固定步输入录制随本目录 [inputs](inputs/) 保存，和原复跑输入逐字节一致。本轮使用验收机已有的 `tmp/xgc-m6-g4/samples/g4-20261218r3/` 输入目录。BehaviorsDemo 的插件授权摘要必须与此前确认的 DLL 与对应描述文件一致。

从仓库根串行执行，输出目录须尚未创建：

```powershell
python xgc/acceptance/m6-samples/verify.py <准备目录> <新输出目录> --player xgc/target/debug/xgc-player.exe --plugin-grant <已确认的DLL_SHA256:描述_SHA256>
```

该复跑读取已有迁出项目和包，保存完整日志、逐步轨迹、采样图及 `receipt.json`。真实跨机源工程隔离和完整 37,255 步的远岸接力另有各自的验收门槛。
