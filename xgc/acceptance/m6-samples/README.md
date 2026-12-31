# M6 原生项目与整包的四场景复验

一键构建成功后，从仓库根运行 [verify.py](verify.py)。脚本只使用发布目录中的 `xgc-player.exe`、`projects/XGame`、`package` 和随仓库保存的 [固定步录制](inputs/)。两种来源均通过 `--scene` 显式选择场景。

| 场景 | 录制文件 | 固定步 | 图形采样步 |
|---|---|---:|---|
| `scenes/showcase.json` | [showcase.input.txt](inputs/showcase.input.txt) | 300 | 1、150、200、300 |
| `scenes/character.json` | [character.input.txt](inputs/character.input.txt) | 264 | 1、85、105、179、264 |
| `scenes/components.json` | [components.input.txt](inputs/components.input.txt) | 300 | 1、60、150、300 |
| `scenes/sandbox.json` | [sandbox.input.txt](inputs/sandbox.input.txt) | 300 | 1、150、300 |

## 运行

先核对构建来源和行为插件，按 `behaviors.dll`、`behaviors.json` 的顺序输入两份已确认的 SHA-256，小写十六进制，以英文冒号分隔。脚本把调用者的 `--plugin-grant` 传给每次回放的 `--trust-native-plugin`。请勿直接把待验文件自行声明的摘要作为授权。

```powershell
$grant = Read-Host '已确认的 DLL_SHA256:描述_SHA256'
$run = [guid]::NewGuid().ToString('N')
python -B -X utf8 xgc/acceptance/m6-samples/verify.py dist/XGC "tmp/m6-$run" --plugin-grant $grant
```

无屏幕时可单独执行 CPU 复验，沿用上面已核对的 `$grant`。

```powershell
$run = [guid]::NewGuid().ToString('N')
python -B -X utf8 xgc/acceptance/m6-samples/verify.py dist/XGC "tmp/m6-cpu-$run" --plugin-grant $grant --cpu-only
```

## 判定

- 每个场景先跑原生项目 CPU，再跑整包 CPU。检查首轮轨迹中的场景、步号、实体和 PCM 采样，要求展示场景有非零音频。各次回放还要确认角色进出触发区、行为插件在同一实体上依次启动和销毁各一次。每个场景的后续逐步世界及 PCM 轨迹必须与本轮第一份 CPU 轨迹逐字节一致。
- 完整复验共 24 次，含 8 次 CPU、8 次无头 GPU 和 8 次实窗。每个场景的四次图形回放还要逐项比较 GPU 指纹、采样 PNG 和 HUD 文本。窗口至少跑满录制时长（每秒 60 步），绘制帧数至少为步数的四分之一，展示场景须启用真实音频设备。
- `--cpu-only` 共 8 次，不初始化图形和实窗。此模式通过仅说明本轮两种来源的 CPU 回放一致，图形、实窗和音频设备仍需完整复验。

输出必须是发布目录外尚不存在的目录。每次保留标准输出、错误日志与回放文件，`receipt.json` 记录 `modes`、`passed`、播放器及输入摘要、逐次结果和失败原因。退出码 0 表示所选模式全部通过，1 表示复验失败，2 表示参数或输出目录错误。

## 无输入对照

以下为[原生切换时的记录](https://github.com/ZC-yycc/XGameEngine/blob/4de91ffbde160a397f05dd78c96918a06f7470ed/xgc/CUTOVER.md)。无输入对照固定 300 步，不能作为上表带录制的预期值。现行交付以本次复验为准。

| 场景 | 固定步数 | 终态哈希 |
|---|---:|---|
| `scenes/showcase.json` | 300 | `9aa5fcdd560eef2b` |
| `scenes/character.json` | 300 | `3fd4dc6216db05a7` |
| `scenes/components.json` | 300 | `24cbb54fb1a09fc6` |
| `scenes/sandbox.json` | 300 | `2cbe12014f40781d` |

行为测试按 60 Hz、每秒 75 度旋转与 0.5 Hz 上下运动计算七个检查点，比较姿势、生命周期及两轮逐步世界摘要。未授权或授权摘要不匹配的库必须拒载。
