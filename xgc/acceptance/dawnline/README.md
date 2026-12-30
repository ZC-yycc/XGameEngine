# 破晓航线验收

> **体裁为验收指南。** [制作与玩法](../../../projects/Dawnline/README.md)面向作者和玩家。这里规定如何复核工程、搬迁后的独立包和实际账户。已测范围见[验证与测量](../../../Docs/决策记录.md#验证与测量)。

从仓库根运行，使用受信任的本次构建。脚本要求全新输出目录，测试存档和结果保留在该目录。

## 源码与包

```powershell
$run = [guid]::NewGuid().ToString('N')
python -B -X utf8 xgc/acceptance/dawnline/route.py dist/XGC "tmp/dawn-$run"
```

[回放检查](route.py)按文件复制并比对工程，体检、无头打开并导出。源码回放后移走工程副本，只把同名的 EXE 和 XGPAK 压成 ZIP 并解压到新位置。对照导出时记录的文件名和 SHA-256，全部相同才执行解压程序的 `--verify`。源码与解压包分别由 `xgc-player` 启动新进程，核对事件顺序、槽位内容、场景顺序、每步世界与音频轨迹。特别关注以下失败。

- 只走不跳就能过关，或角色落入间隙后悬空。起点和第一座信标之后都要复验。
- 主动复位或读档改变了已保存的进度。分别从第一、第二座信标和通关后重开，再玩后应能读回零进度。
- 存档截断后误报续玩。用独立目录放入截断存档，启动时须提示读档失败，静置不应改写原件。
- 两端同时误开入口、没有换场或没有声音。用全新用户目录完整跳八次，必须进通关场景，两场景均有非零混音。再用另一份空目录改变输入节奏，两次下坡分别晚 6 步起跳，下一跳提前 6 步按下并松开，仍须依次点亮三座信标。

Windows CI 跑上述命令。独占 GPU 时换新目录并加 `--gpu`，对照完整路线第 1、135、507 步和坏档第 20 步的 PNG 和 HUD 原文。查看 `results.json`、两侧同名的 `trace.txt` 和日志。

## 手柄输入

在仓库根用同版播放器执行 `python -B -X utf8 xgc/acceptance/dawnline/pad_route.py <xgc-player.exe> <新输出目录> --gpu`。[脚本](pad_route.py)只修改工程副本中的输入表。先用键盘跑完整路线，再用左摇杆和 South 重放，核对三座信标和抵达终点的事件、每步轨迹、三张画面及 HUD 文本。另用脚本副本检查 Lua 查询、同一步短按、模拟轴和断开时仅释放一次。

实机另验。Windows 下将输出目录的 Dawnline 副本分别在编辑器 **Game** 与独立播放器中运行。连接 XInput 手柄，推住左摇杆后切换到其他窗口再返回，拔插后也重复。角色须保持静止，回中后重新推动才移动。用下方面键起跳，走完全程。不要把自动回放当成实物插拔结果。

## 游戏内输入范围

从仓库根执行 `python -B -X utf8 xgc/acceptance/dawnline/context_route.py <xgc-player.exe> <新输出目录> --window`。[六步记录](context_route.py)在工程副本中让空格分别触发跳跃与恢复，D 分别控制移动和选择。进入菜单后按住两键，均不能直接触发。E 始终可用。松开并在同一步重按，确认旧释放不送入新状态。回到游玩后验证按住不移动和同一步短按。对照无头和实窗日志中的 `CONTEXT OK`、轨迹、三张图及 HUD。另用 `cargo test --manifest-path xgc/Cargo.toml -p xgc-host --features editor-window --test input input_context_` 核对玩家改键冲突与无效目标。

## 触摸输入

从仓库根运行 `python -B -X utf8 xgc/acceptance/dawnline/touch_route.py <xgc-player.exe> <新输出目录> --window`。在临时副本中用六步验证双指编号、位置、压力、静止、取消、同一步按下松开和主指针。核对无头与独立窗口的轨迹、第 1、3、6 步画面及 HUD。另跑 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-host --features editor-window --test touch` 和 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-player --lib touch_`。实机另测在 Game 中缩放与裁切触点、双指交错、触摸取消、失焦和菜单滑块。验证 HUD 每次有效点按只触发一次。

## 核对交接包

**构建端。** 在健康的 Windows 机器上完成[源码与包](#源码与包)复验。命令成功退出后使用本轮输出的 `交接/Dawnline-Windows.zip`。脚本在回放结束后复查安装目录和 ZIP，再把 `待验` 改名为 `交接`。保留失败现场，换新目录重跑。不要分发整个验收目录，里面有工程和测试存档。

将源码提交号、`results.json` 中的版本、`zip_sha256` 和签发情况记录在交付单上。`zip_path` 相对于本轮验收输出目录。通过独立可信渠道提供 ZIP 摘要和本次提交的[安装检查脚本](verify-install.ps1)。同目录的 `.zip.sha256` 便于复核，不能证明发布者身份。`package` 是游戏内容摘要，不能用来核对 ZIP 或启动程序。

**接收端。** 验收人员可用 Windows PowerShell 5.1，不需要 Python 或引擎。按本机脚本执行策略运行已核实来源的脚本。以下示例在 ZIP 与脚本所在目录执行。使用全新的解压目录，核对后再将游戏目录设为两名测试账户均只读。

```powershell
$sha = Read-Host '输入独立取得的 ZIP SHA-256'
$zip = '.\Dawnline-Windows.zip'
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $sha) { throw '压缩包摘要不符' }
$dest = Join-Path $PWD ('trial-' + [guid]::NewGuid().ToString('N'))
Expand-Archive -LiteralPath $zip -DestinationPath $dest
$game = Join-Path $dest 'Dawnline-Windows'
& .\verify-install.ps1 -Archive $zip -Sha256 $sha -Install $game
```

脚本只读打开 ZIP 与安装文件，不执行游戏，不接触存档。记录 `Dawnline OK` 后再双击 `Dawnline.exe`。若报错，保留原件，核实版本并重新取得完整包。两名玩家结束后用同一份 ZIP 和摘要重跑最后一行。出现差异时记录文件名，保留失败结果。

[交接回归](test_handoff.py)验证损坏副本不会进入启动步骤、额外文件和回放期间的 ZIP 变化不会被忽略。Windows CI 另用系统解压工具和安装检查脚本复验。实际账户切换和实窗体验仍按[目标机交接](#目标机交接)操作。

## 原生窗口

从仓库根目录用 Windows 100% 缩放和 Pillow 运行[客户区复验](native_window.py)。检查每种尺寸的游戏首屏与设置页。游戏应直接铺满客户区，按 Esc 才出现菜单。确认最小化还原后可保存俄语，重启画面与设置一致，安装目录摘要不变。另用[玩家设置](../README.md#玩家设置)检查改键和分区。

```powershell
python -B -X utf8 xgc/acceptance/dawnline/native_window.py dist/Dawnline-Windows "tmp/native-$([guid]::NewGuid().ToString('N'))"
```

## 运行时基础内存与首屏

使用与下节相同的 Windows 环境。在仓库根目录分别运行两款正式游戏，退出其他图形测试。对比不同版本时固定关卡、分辨率、驱动和电源模式，按新旧交替顺序重新启动进程，各取至少三次。每次运行都会隔离存档、核实窗口、保存画面和 `results.json`，并核对安装目录未变。

```powershell
foreach ($name in 'Dawnline','XGame') {
    python -B -X utf8 xgc/acceptance/dawnline/runtime_memory.py "dist/Games/$name-Windows" "tmp/$name-$([guid]::NewGuid().ToString('N'))"
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
}
```

[采样程序](runtime_memory.py)在窗口就绪后再热身 5 秒，随后采样 12 秒。报告私有工作集、总工作集和提交内存的中位数，另判私有工作集采样峰值。进程 CPU 时间除以墙钟秒数只衡量总负载，不代替帧耗。门槛用于本机同一场景的回归，跨设备先核对[测量条件与归因](../../../Docs/决策记录.md#游戏运行时基础内存重构方案)。

将 `XGC_RUNTIME_PACKAGE` 指向配对的 `Dawnline.xgpak` 绝对路径。进入 `xgc`，运行 `cargo test --release --locked -p xgc-player --lib sample_runtime_frame -- --ignored --nocapture`。该[离屏基准](../../crates/xgc-player/src/view/hud_bench.rs)使用首步世界和项目画质，要求设备支持时间戳。首帧涵盖包加载、首步、建图形设备到队列完成。再预热 12 帧，计 96 帧提交与等待完成的墙钟时间，另测 32 帧已接入的 GPU 通道，核对相同设备和世界哈希。首帧不含操作系统启动进程和实际屏幕刷新。

## 设置菜单内存复验

在支持 `PROCESS_MEMORY_COUNTERS_EX2` 的 Windows 上使用 100% 缩放、Pillow 和同一显卡驱动。先构建 Release，在仓库根目录运行[交互采样](menu_memory.py)。每轮使用新证据目录和隔离存档。不要同时运行其他图形基准。

```powershell
python -B -X utf8 xgc/acceptance/dawnline/menu_memory.py dist/Games/Dawnline-Windows "tmp/menu-$([guid]::NewGuid().ToString('N'))"
```

以 1280×720 普通游戏移动指针并静置后的私有工作集为基准，默认三轮，可用 `--rounds 6` 延长。每轮都要走完 2,000 条移动消息、关闭及画面核实。所有菜单采样的峰值相对基准最多增加 50 MiB，末次关闭后采样峰值相对首次最多增加 10 MiB。核对 `results.json` 中的原始样本、各段私有提交与进程 CPU 时间。后者包含所有线程，用实际墙钟时长对照。跨机器不要直接比较绝对占用，短于采样间隔的尖峰可能漏计。

## 独立程序实窗

按[游戏指南](../../../projects/Dawnline/README.md#编辑与导出)生成玩家目录。在安装了 Pillow 的 Windows 桌面上使用 100% 缩放，保持游戏在前台且无遮挡。验收期间不要切换窗口。游戏没有焦点时，脚本会在桌面空闲时请求激活本次启动的窗口。5 秒后仍无焦点或发送按键时失焦，本轮输入无效，须换新目录重测。

```powershell
python -B -X utf8 xgc/acceptance/dawnline/windows.py dist/Dawnline-Windows "tmp/dawn-window-$([guid]::NewGuid().ToString('N'))"
```

[实窗脚本](windows.py)向副本的 1280×720 窗口发送按键和点击。每种语言用独立的用户数据目录，从设置切换，跳到第一座信标，坠落、主动复位、退出、重开、通关并重玩。简中另在第二座信标和通关后关窗，再按 E 重玩。其余语言连续跳完后六段并点击按钮。

连续六跳时全程按住 D，脚本读取第二座信标的存档时刻以校准后面三跳的按键时间。限时内没有落盘、最终进度不符或截图文件损坏均为失败。保留现场和分段用时。脚本还会核对偏好与安装文件。

轮询只看目录项的修改时间和文件大小，确认结果时再打开存档核对实际进度。用 `python -B -X utf8 xgc/acceptance/dawnline/test_windows.py` 验证等长替换也能被察觉，同时确认故障测试的普通只读句柄仍会阻止替换。

操作后允许等候设置或进度文件落盘，额外等待上限为 2 秒。记录等待时间，重启时直接检查上次进度。人工逐语查看设置、开局、操作、点亮、坠落、返回、续玩、通关和重玩截图，核对缺字、越界、按钮、数字和进度条。检查设置里的 R 键动作名已翻译。另用编辑器打开工程副本，Play 到第一座信标，核实只写预览分区。停止后从面板导出，与同一构建的命令行成品逐文件比较。

### 保存失败与重试

在实窗命令末尾加 `--save-errors` 并使用新输出目录。各语言分别完成前两座信标，第三座到达前占用本轮的测试存档。检查通关时暂停、Esc 和遮罩点击不会关闭提示。第一次重试应仍失败，释放文件后再按重试才可保存。重开应直接看到飞船。简中额外选择一次“不保存，继续游戏”，关窗后应从第二座信标恢复。

复核 `save-failure.png`、`retry-failure.png`、`saved.png` 及简中的 `skipped.png` 和 `resume-after-skip.png`。核对提示和按钮语言、范围、可读性，禁止把路径和系统报错作为玩家提示。脚本检查失败和跳过时的原档字节，以及重试写入的关卡、进度和重开结果。

### 存档失败时关窗

从仓库根目录执行，使用与上文相同的桌面条件。每种语言启动五次，各用一个独立的测试用户目录。

```powershell
python -B -X utf8 xgc/acceptance/dawnline/windows.py dist/Dawnline-Windows "tmp/dawn-close-$([guid]::NewGuid().ToString('N'))" --close-errors
```

1. 第一次在第一座信标退出，第二次续玩至第二座并退出。
2. 第三次占用旧档后通关。连续请求关窗，按 Esc，点击遮罩，再点 **保存并退出**。写入仍被占用时，必须保留原档并提示失败。取消退出后应回到重试提示。重新关窗并选择 **不保存，退出游戏**，核对旧档逐字节不变。
3. 第四次确认从第二座继续。重复故障步骤，解除占用后先确认游戏仍在等待选择，再点 **保存并退出**。程序应自行正常退出。存档必须来自切场前的山脊，进度为 3。
4. 第五次应直接看到通关画面。按 E 重玩，进度为 0。确认整轮轨迹为 `[1, 2, 2, 3, 0]`，语言保留，安装文件不变。

逐语复核 `quit-skip*.png` 和 `quit*.png` 对应的退出、再次失败及取消画面，结合 `resume-after-skip.png`、`summit.png` 核对恢复位置。按钮操作见[用户数据与存档](../../docs/user-guide.md#用户数据与存档)。

## 目标机交接

遵循[独立目标机要求](../README.md#独立游戏导出)。由另一名玩家在无开发环境的 Windows 上[核对交接包](#核对交接包)，使用两个实际账户完成下列步骤，留存机器、系统、显卡、字体、各步结果和失败截图。只记录账户代号。

1. 账户 A 选一种语言，到第一座信标后关闭游戏。
2. 账户 B 第一次启动应从起点开始。选另一种语言，到第二座信标后关闭。
3. 切回 A，确认语言与第一座信标，试一次坠落后继续到飞船。关窗重开仍在通关页，再玩后进度归零。
4. 切回 B，确认语言和第二座信标不受影响。通关后按按钮重玩，复核安装文件摘要和六语显示。

另请未参与制作的开发者按[空工程流程](../../docs/user-guide.md#从空文件夹创建工程)独立完成一关，记录需要询问或离开编辑器的步骤。测试机临时目录隔离和脚本输入只能作为本机证据。
