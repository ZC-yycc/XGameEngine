# LanternHarbor 原生验收项目

本目录的运行入口为 [LanternHarbor-xgc/project.xgc](LanternHarbor-xgc/project.xgc)。两个场景共 43 个实体，脚本使用清单中的 JSON 场景路径切关。验收工具复制原生项目到独占工作目录，只在副本上改动灯塔脚本。

- [航程输入](inputs/voyage-895.input)覆盖收集灯笼、切关和灯塔通关，固定运行 895 步。
- [逐帧轨迹](inputs/voyage-895.trace)记录世界状态、实体数、音频采样和 PCM 摘要。基包与候选包的轨迹都须与此一致。
- [M6 演练](../m6-real/README.md)说明发布者验签、搬迁、增量更新和发布回滚。

在仓库根目录运行一键构建后，可直接用发布播放器复验。输出目录须未被占用。

```powershell
$root = 'xgc/acceptance/real-project'
$out = "tmp/voyage-$([guid]::NewGuid().ToString('N'))"
& ./dist/XGC/xgc.exe check "$root/LanternHarbor-xgc"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
& ./dist/XGC/xgc-player.exe "$root/LanternHarbor-xgc" 895 --replay "$root/inputs/voyage-895.input" $out
if ($LASTEXITCODE) { exit $LASTEXITCODE }
if (Compare-Object (Get-Content "$root/inputs/voyage-895.trace") (Get-Content "$out/trace.txt") -SyncWindow 0) { throw '逐帧轨迹不同' }
```

`migration/` 和 `inputs/` 中除上述航程及逐帧轨迹外的对照文件是历史取证资料，不参与现行构建、交付、测试或回滚。
