# LanternHarbor 严格视觉对等复核

2026-12-18 的游戏相机回放与旧端截图对照存在内部结构性余差。旧端 `--headless --screenshot`
按场景包围球重算近远裁剪面，新端播放器 `--capture` 使用游戏相机的裁剪面。两者都保持
真实相机方向，画面主体布局一致，但方向光级联阴影的纹素密度与选层会有差异。

历史结果直接使用已归档的原图和分析，避免重复留档。

| 回放步 | 全部结构性像素 | 轮廓带 | 内部结构性像素 | 其中 HUD 内部 | 严格内部线 |
|---|---:|---:|---:|---:|---|
| Harbor 300 | 749 | 574 | 175 (0.0190%) | 0 | 未达 |
| Lighthouse 895 | 325 | 207 | 118 (0.0128%) | 0 | 未达 |

- 原始报告：[Harbor](../diff/harbor-300.parity.txt) · [Lighthouse](../diff/lighthouse-895.parity.txt) · [Harbor 301 对照](../edge/parity-301.txt)。
- 分区归因：[Harbor](../diff/harbor-300.analysis.txt) · [Lighthouse](../diff/lighthouse-895.analysis.txt)。严格内部余差全部在场景区域，HUD 的余差均在轮廓带。
- [港口局部放大](crops/harbor-cluster.png)依次为旧端、XGC、差值放大六倍，分别显示浮标与箱子阴影的边缘差异。复现 `python xgc/acceptance/m6-real/evidence/g3-strict-parity/crops/crop.py <输出.png>`，本机复跑 SHA-256 与留档逐字节一致。

同口径验收由 `xgc-player` 的忽略测试 `lantern_harbor_replay_matches_legacy_shot_camera` 执行。
仍走同一套输入、固定步和 895 步逐帧轨迹，截图共用 `SceneView::render_shot`，核对同机 GPU
指纹、原轨迹、总差异 ≤2%、结构性 ≤0.1%、内部 ≤0.01%。播放器 `--capture` 继续记录实际游戏相机。

2026-12-21 用冻结旧端重新生成 [Harbor 300](legacy-recheck/harbor-300-r1.json) 与
[Lighthouse 350](legacy-recheck/lighthouse-350-r1.json) 截图（RTX 2060 / Vulkan / NVIDIA 610.88），
两份 PNG 与已留档旧图 SHA-256 一致，分别为
`6db86309f9940a545dd6991a2ae918bf75c23492b6f81c8d0faedaf0ff5a46e5` 和
`75b16565b398f421b9349b627ec29ecf90bed3f997dacbe9c7740190e828ad08`，故不复制原图。

首次同取景回放在切关后截图时暴露 `xgc-shadow-instances` 缓冲越界，第一次 12 个投射体实际
分配 768 B，错误记账为 1024 B，第二次 13 个投射体写入 832 B 时 wgpu 拒绝。
[真实回放红灯](shot-overrun-red.log)与[最小复现红灯](shadow-growth-red.log)均有同一校验错误。
修复后按 2 的幂分配实际缓冲并直接以 `Buffer::size()` 判定能否复用，避免另外维护记账容量。
[方向光、点光、软阴影、蒙皮阴影 17 个回归全绿](shadow-growth-green.log)，包括同一渲染器
先渲 12 个再渲 13 个投射体的回归。

修复后的同取景回放 [完整通过](shot-fixed.log)，895 步固定轨迹仍与[原生 GPU 回放](../xgc-gpu/voyage-895-r1/trace.txt)
逐字节相同（SHA-256 `7e0f94097acbe9750bc9560c54e09c72da5e34d7ef1f842f14ad4d7cdd933b39`）。
原始分桶见 [parity.txt](shot-fixed/parity.txt)，阈值没有修改。

| 回放步 | 总像素差异 | 结构性 | 内部结构性 | 严格同取景 |
|---|---:|---:|---:|---|
| [Harbor 300](shot-fixed/frame-300.png) | 1,808 (0.1962%) | 218 (0.0237%) | 8 (0.0009%) | 通过 |
| [Lighthouse 895](shot-fixed/frame-895.png) | 2,650 (0.2875%) | 52 (0.0056%) | 2 (0.0002%) | 通过 |

截图验收测试二进制 SHA-256 `e3b408e68a40015e2c58a070d53f5d50065713b1c18b31356a96bd3da55e7ad1`，
普通 player 二进制 SHA-256 `75ea213ea506791d089dd1ec97fb6a828577de966f4e6386e2332d8788286f33`。

在 `xgc/` 下运行（两个环境变量使用绝对路径，输出目录必须尚未创建）：

```powershell
$env:XGC_PLAYER_REAL_REFERENCE = '<同机重录旧端 PNG 和 JSON 的目录>'
$env:XGC_PLAYER_REAL_EVIDENCE = '<新证据目录>'
cargo test --locked --offline -p xgc-player --lib lantern_harbor_replay_matches_legacy_shot_camera -- --ignored --nocapture --test-threads=1
```

旧端参考文件名为 `harbor-300-r1.{png,json}`、`lighthouse-350-r1.{png,json}`。两张截图分别由
`--headless --frames 300`（`harbor-300.json` 输入）与 `--headless --frames 350`
（`lighthouse-350.json` 输入，临时项目的 `entry_scene` 改为灯塔单关）生成，均使用
`--shot-size 1280x720 --screenshot <图片> --report <JSON> --input-script <输入>`。

另一次尝试获取无桌面叠加的真实编辑器窗口（2026-12-18 02:25）实际被另一空白窗口遮挡，
不能用于验收。原始截图和脚本保存在验收机 `tmp/xgc-m6-g2/run-20261218-0225-clean/` 和
`tmp/xgc-m6-g2/capture-clean.ps1`；已通过实窗打开的原始证据仍在 [g2-editor-window](../g2-editor-window/)。
