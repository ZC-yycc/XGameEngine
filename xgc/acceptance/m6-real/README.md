# LanternHarbor 发布与恢复验收

[原生项目](../real-project/README.md)的基包与候选包分别由当前 XGC 构建。候选只改变灯塔脚本中的通关日志。两包都应在 895 步内完成航程，世界和音频逐帧一致，日志能证明运行了指定版本。所有命令从仓库根目录运行，使用 Windows、Python 3.11 以上及工作区指定的 Rust 工具链。

## 原生签名包隔离回滚

[工作流](../../../.github/workflows/xgc.yml)中，`check` 生成候选包，`delta` 独立构建基包。两个任务都按 [delivery.py](delivery.py) 核对项目、打包、生成一次性测试密钥、签发并验签，传输前移除私钥。`rollback` 不检出源码，分别接收两份交付物，并从任务输出取得两份清单摘要。

接收端先核对清单和验收入口，再由 [isolation.py](isolation.py) 校验每个文件、项目与提交、航程输入和两份内容的差异。两包的发布者公钥各自固定在经独立摘要验证的交付清单中。播放器启动时验证包签名。演练完成或候选包启动失败时都从现场恢复基包，并复核其逐帧轨迹。只有全部步骤成功才生成 `trial/result.json`。独立运行器验收与物理机验收分开记录。

以下命令在本机创建一轮独立演练。真实传输时，务必从可信构建任务独立取得清单摘要，不能信任接收目录自己声称的摘要。

```powershell
$tools = 'xgc/acceptance/m6-real'
$work = Join-Path $PWD "tmp/m6-$([guid]::NewGuid().ToString('N'))"
$kit = "$work/kit"
$pins = @{}
foreach ($role in 'base','current') {
    $receipt = python -B -X utf8 "$tools/delivery.py" $role --work "$work/$role" --dest "$kit/$role"
    if ($LASTEXITCODE -or $receipt -notmatch 'sha256=([a-f0-9]{64})$') { throw '构建交付物失败' }
    $pins[$role] = $Matches[1]
}
$common = @('--kit', $kit, '--base-sha256', $pins.base, '--current-sha256', $pins.current)
$header = "$kit/current/delivery.json"
if ((Get-FileHash $header).Hash -ne $pins.current) { throw '候选清单摘要错误' }
$files = (Get-Content $header -Raw | ConvertFrom-Json).files
foreach ($name in 'isolation.py','switch_drill.py') {
    if ((Get-FileHash "$kit/current/$name").Hash -ne $files.$name) { throw '验收入口摘要错误' }
}
python -I -B -X utf8 "$kit/current/isolation.py" @common --out "$work/trial"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
```

## 切换脚本中断后恢复基包

[switch_drill.py](switch_drill.py) 只终止本轮创建的子进程。分别在移出基包、启用候选包、移出候选包、恢复基包后中断。每处先验证持锁期间拒绝接管，再强制终止并连续恢复两次。恢复须识别同一根目录、原始目录身份、原始摘要和切换前轨迹。若归属冲突则保留现场。两次恢复各自记录回执，不能代替完整演练成功记录。

```powershell
python -I -B -X utf8 "$kit/current/switch_drill.py" @common --out "$work/cuts"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
```

实际切换被中断后，使用原两份摘要对原演练目录执行 `isolation.py` 并追加 `--recover`。已经有成功回执的目录拒绝接管。

若 Windows 报目录改名失败，先在现场确认演练进程已退出并释放相关文件句柄。保留 `switch.json` 和所有版本目录，确认占用解除后再恢复。出现身份或目标冲突时先核对现场归属，切勿手工覆盖或删除目录。短时占用的处理范围见[决策记录](../../../Docs/决策记录.md#验证与测量)。

## 发布者签名与本机搬迁

[portable_relocation.py](portable_relocation.py) 在完整包与更深层的搬迁副本上分别验证同一份签名，比较文件表、逐帧轨迹和终态。以下命令沿用上面已核验的本机候选包。

```powershell
$pkg = "$kit/current"
$pub = (Get-Content $header -Raw | ConvertFrom-Json).publisher
python -B -X utf8 "$tools/portable_relocation.py" --player "$pkg/xgc-player.exe" --package "$pkg/package" --input "$pkg/voyage-895.input" --publisher $pub "$pkg/release.sig" --out "$work/relocated"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
```

## 跨构建机增量复验

[delta_transfer.py](delta_transfer.py) 的 `produce` 只凭基包清单生成候选增量，并额外生成一份完整候选包用作逐文件对照。传输物只含增量、测试签名和回执。另一任务的 `consume` 独立生成基包，移除项目副本后验签并应用增量。复验同时比较目标包完整文件表、60 步运行结果和基包原始字节。

```powershell
python -B -X utf8 "$tools/delta_transfer.py" produce --work "$work/producer" --transfer "$work/transfer"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
python -B -X utf8 "$tools/delta_transfer.py" consume --work "$work/consumer" --transfer "$work/transfer"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
```

## 发布进程中断与离线恢复

切换演练还会把签名候选包复制到独立目录，模拟正式包已移入带事务标记的 previous 目录。调用两次 `recover-package` 后，必须与原包逐文件相等，并由播放器对恢复副本再次验签和回放。CLI 发布进程中断测试见 [cooked_publish.rs](../../crates/xgc-cli/tests/cooked_publish.rs)。

[publish_rollback_drill.py](publish_rollback_drill.py) 在独立副本检查打包覆盖、回滚、缺模型时优先恢复、脚本或世界被改动后拒载。该演练的输出目录必须全新。

```powershell
$source = 'xgc/acceptance/real-project'
python -B -X utf8 "$tools/publish_rollback_drill.py" --xgc "$kit/current/xgc.exe" --player "$kit/current/xgc-player.exe" --project "$source/LanternHarbor-xgc" --inputs "$source/inputs" --work "$work/publish"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
```

手动比较两幅同尺寸截图时可用 [analyze_diff.py](analyze_diff.py) 的 `--reference`、`--candidate`、`--out` 和 `--tag` 参数，需要额外安装 Pillow。
