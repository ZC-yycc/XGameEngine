# cooked 包搬迁隔离复验

2026-12-22 在 Windows 验收机上用当前 XGC 构建生成 LanternHarbor 的 39 文件 cooked 包，再把整包复制到更深的独立目录。原包和搬迁包均使用相同的 895 步输入回放，终态摘要、逐帧 trace 和包文件表逐字节一致。回放期间原包文件表保持不变。

机读回执见 [`portable-relocation-20261222.json`](portable-relocation-20261222.json)。两份包文件表摘要和 trace SHA-256 均为

`d2fbc31c603c060c6a8baba6a70410e47faf3c7967484e17c1c7f19db8b1b6a7`

和

`7e0f94097acbe9750bc9560c54e09c72da5e34d7ef1f842f14ad4d7cdd933b39`。

当前复跑另外保留了 [`portable-relocation-20261222-env.json`](portable-relocation-20261222-env.json)。回执记录播放器 SHA-256、系统版本、处理器以及可用的 NVIDIA 驱动摘要，方便第二台验收机逐项对照。该环境指纹来自本机，不能当作跨机结果。

## 复跑

先准备一个已经成功生成的 cooked 包，输出目录必须不存在。命令只写 `--out`。

```powershell
python xgc/acceptance/m6-real/portable_relocation.py `
  --player xgc/target/debug/xgc-player.exe `
  --package <cooked-package> `
  --input xgc/acceptance/real-project/inputs/voyage-895.input `
  --frames 895 `
  --out tmp/xgc-m6-portable/<timestamp>
```

脚本会在输出目录下建立更深的 `relocated-package/nested/package`，分别回放原包和搬迁包，保存 stdout、stderr、trace 和机读回执。它只证明包内路径不依赖原包根目录，不能证明另一台机器的驱动、文件系统、显存或发布回滚行为。因此 `cross_machine_gate_closed` 明确保持 `false`，跨机门槛仍需第二台验收机执行同一回放并保留独立环境摘要。新版脚本会在回执的 `environment` 字段中写入本机指纹。
