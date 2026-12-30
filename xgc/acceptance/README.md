# XGC 验收入口

- [M1 Agent 任务](m1/README.md)提供题目与独立执行回执。
- [M2 远岸接力](m2-course/README.md)从 XGame 原生工程生成三关，核对游玩和整包回放。
- [破晓航线](dawnline/README.md)使用从空目录建立的独立工程，覆盖信标续玩、六语实窗和目标机交接。
- [M3 预制体写回](m3-apply/README.md)与[实窗操作](m3-mouse/README.md)分别验证三入口一致性和实际交互。
- [M4 场景装载失败](m4-scene-failure/README.md)验证失败时保留活动世界。
- [M6 原生包发布与恢复](m6-real/README.md)使用 [LanternHarbor](real-project/README.md) 验收签名、增量和回滚。[XGame 场景回放](m6-samples/README.md)对照编辑项目与独立游戏包。
- [六场景联合验收](#六场景中档联合验收)使用[中档预算](#中档预算)。独立场景还有 [S1 静态城](s1/README.md)、[S3 骨骼人群](s3/README.md)、[S5 流式遍历](s5/README.md)、[S6 编辑器](s6/README.md)。

## 存档与续玩

从 `xgc` 目录运行。跨进程用例需要同一次构建的 CLI 和播放器，子进程使用独立临时用户目录。测试通过后再核对[只读安装实测](../../Docs/决策记录.md#验证与测量)。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo build --locked -p xgc-cli -p xgc-player
if ($LASTEXITCODE) { throw '请先完成构建' }
$env:XGC_CLI_EXE = (Resolve-Path target/debug/xgc.exe).Path
$env:XGC_PLAYER_EXE = (Resolve-Path target/debug/xgc-player.exe).Path
cargo test --locked -p xgc-editor --test user_data -- --include-ignored
cargo test --locked -p xgc-editor --lib damaged_slot
cargo test --locked -p xgc-store -p xgc-host --test savegame
```

- [跨进程回归](../crates/xgc-editor/tests/user_data.rs)从空目录建工程，核对同名工程、独立另存、搬迁、重打包与回滚。脚本首步写入检查点，再次启动读取，第二步断言实体位置和变量。Play 和 CLI 分别产生自己的槽位，正式档保持原样。
- 在 Windows 上另取该用例的临时包副本，使用空的临时 `LOCALAPPDATA`。仅对副本拒绝写入，先确认直接建文件被拒绝，再启动两次 `xgc-player <副本> 2`。核对先存后读、终态一致、游戏包不变，最后恢复副本权限。只读测试与干净机器整关交付分开记录。

## 玩家设置

从 `xgc` 目录运行。实窗脚本要求 Windows、100% 缩放、Python 3.10 以上与 Pillow，输出目录必须不存在。以用户目录隔离进程，不修改真实账户设置。记录本机安装的补充语言和字体。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --locked -p xgc-player -p xgc-host --lib -- settings_tests six_languages remaps_preserve player_view_frames --nocapture
if ($LASTEXITCODE) { throw '设置或渲染回归失败' }
cargo build --locked -p xgc-cli -p xgc-editor
if ($LASTEXITCODE) { throw '编辑器或 CLI 构建失败' }
cargo build --locked -p xgc-player
if ($LASTEXITCODE) { throw '请先完成构建' }
python -B -X utf8 acceptance/m3-mouse/scripts/verify_settings.py "../tmp/settings-$([guid]::NewGuid().ToString('N'))"
```

- 另建空目录，设置 `$env:XGC_PLAYER_UI_SHOTS` 为它的绝对路径。运行 `cargo test --locked -p xgc-player --lib native_menu_six_languages_and_physical_sizes`。检查三档尺寸、常规、键盘与手柄三页共 54 张图的字形、正负方向、焦点与按钮范围。完成后清除本次环境变量。再用[原生窗口](dawnline/README.md#原生窗口)复核独立游戏的实际输出。
- [手柄回归](../crates/xgc-player/src/window/settings_tests/controller.rs)由首帧回归在隔离进程内执行。验证手柄打开菜单和录入、多个按键及断开保护、检测备用键冲突、还原与取消、失败保留草稿及重试。重启后 A 不再跳跃，X 能通过脚本移动角色。另接 XInput 实机按[玩家设置](../docs/user-guide.md#玩家设置)操作，检查长按确认不触发游戏动作、失焦取消录入和重新连接。采样注入不替代物理设备验收。
- 键盘页录入 Ctrl+Shift+D，确认它和右移 D 同时标出共用，失焦取消下一次录入。首帧回归再将跳跃从 J 改为 Ctrl+Alt+Shift+K，重启复核 HUD 提示、手柄备用按钮，以及缺少 Ctrl 和完整组合的脚本响应。
- 运行 `cargo test --locked -p xgc-host --features editor-window --test input chord_release_`。用同一段 Lua 对照状态快照、原生窗口队列和编辑器输入。单按 D 不得释放带修饰键的动作，先按 Ctrl+D 后换成 Shift 再松开 D，只报告 Ctrl+D 的释放。
- [首帧回归](../crates/xgc-player/src/window/settings_tests.rs)对比改键前后的动作、脚本语言、最终音频样本和画质参数。另测坏文件、写入失败、存档保护与回放目录。[视口测试](../crates/xgc-player/src/view.rs)比较切换前后及恢复后的像素。
- [实窗脚本](m3-mouse/scripts/verify_settings.py)从 LanternHarbor 副本打包，通过真实窗口保存、取消、重开和重置。核对两个临时用户目录、两个游戏身份。编辑器播放、暂停、单步、停止后，确认没有创建试玩设置，正式玩家设置不变。可编辑副本允许首次生成空工程锁，玩家包逐文件比对。查看输出目录的 `results.json`。
- 另按[只读安装步骤](#存档与续玩)对临时包副本拒绝写入。这次不传帧数，通过[设置面板](../docs/user-guide.md#玩家设置)切换六语、拖动音量条、改画质与按键。保存并退出，启动第二个窗口核对所选项和百分比，确认游戏包不变且没有创建存档，恢复临时包权限。与[实测记录](../../Docs/决策记录.md#验证与测量)对照。

## 六语界面

沿用[玩家设置](#玩家设置)的环境要求。以下命令从 `xgc` 执行。先按[源码项目准备步骤](../../README.md)生成 XGame 原生清单与可信插件，确认所用 DLL 及插件描述来自自己的构建。用新目录存放本次游戏包及截图。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --locked -p xgc-asset -p xgc-host -p xgc-render -p xgc-player -p xgc-cli --lib --test native_project_check -- localization localized_hud font:: settings::words::
if ($LASTEXITCODE) { throw '词条、字形或排版回归失败' }
cargo test --locked -p xgc-cli --bin xgc localized_shot -- --ignored --nocapture
if ($LASTEXITCODE) { throw 'GPU 截图对照失败' }
cargo build --locked -p xgc-cli -p xgc-editor
if ($LASTEXITCODE) { throw '编辑器或 CLI 构建失败' }
cargo build --locked -p xgc-player
if ($LASTEXITCODE) { throw '构建失败' }
$dir = "../tmp/hud-$([guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Path $dir | Out-Null
$env:XGC_PLAYER_PLUGIN_TRUST = (Get-Content -Raw target/release/xgame-plugin-trust.txt).Trim()
& target/debug/xgc.exe check ../projects/XGame
if ($LASTEXITCODE) { throw '请先处理体检问题，包括本机缺字' }
& target/debug/xgc.exe pack ../projects/XGame "$dir/package"
if ($LASTEXITCODE) { throw '打包失败' }
python -B -X utf8 acceptance/m3-mouse/scripts/verify_localization.py "$dir/proof" --project ../projects/XGame --package "$dir/package"
```

- [关卡字形](../crates/xgc-render/src/font/portable.rs)和[设置菜单](../crates/xgc-host/src/window/settings/words.rs)在不加载系统字体的条件下检查两个工程的词条、六语设置和按键。对照[体检提示](../docs/user-guide.md#六语界面)，确认仅本机有字形时提示来源，实际缺字时仍报错。
- [排版回归](../crates/xgc-player/src/window/localized_hud.rs)读取真实场景的 7 个 UI 实体和原脚本，对照六语、长键名、四位计数、文字边界与亮背景对比度。[截图回归](../crates/xgc-cli/src/render/settings_tests.rs)对比词条、预期文字和不同数字的 GPU 输出。
- [窗口脚本](m3-mouse/scripts/verify_localization.py)核对保存后的语言、键位、工程与包内容，在 `proof` 下记录程序与图片摘要。截取本轮启动的窗口客户区。人工逐张核对 `player` 的 8 张图和 `play` 的 4 张图，文件名前缀为预期计数。查标题、提示、按钮和计数有无缺字、遮挡、越界。
- 独立游戏简中默认提示 E。点按钮再点右侧计数只增加一次。切繁中并改成 J，按 E 仍为 1，按 J 变为 2。依次切英语、日语、韩语、俄语，每次点击一次，按钮与右侧计数均应从 3 增至 6。换语言不得重置计数，提示应保持 J。
- 独立游戏已保存俄语和 J 后启动编辑器。新试玩仍用简中和 E。点击后为 1，按 J 后仍为 1，按 E 后为 2。停止和退出后校验两处设置。

**扩充回退字库。** 普通构建直接嵌入仓库内的字库，无需联网。维护时使用 Python 3.12、fonttools 4.60.1 和 [Noto Sans CJK SC Regular 2.004 原件](https://github.com/notofonts/noto-cjk/blob/523d033d6cb47f4a80c58a35753646f5c3608a78/Sans/OTF/SimplifiedChinese/NotoSansCJKsc-Regular.otf)。在 `xgc` 中运行 `python -B -X utf8 ../tools/subset-font.py <原件路径> [额外的 UTF-8 文本路径...]`。[脚本](../../tools/subset-font.py)核对原件摘要，收集当前界面与示例的字符，保留来源和许可，给裁剪结果改名。额外文本可包含新项目的词条和动态参数。更新后重跑本节回归并重建程序，在[关卡导出复验](dawnline/README.md)中核对程序仅嵌入一份字库和完整许可。

## 独立游戏导出

Windows x64 使用[导出指南](../docs/user-guide.md#导出-windows-独立游戏)。以下命令在 `xgc` 目录执行。运行目录与许可应来自自己核实过的构建。对带插件的工程，验收者需要独立持有本次 DLL 和插件描述的摘要对。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo build --locked -p xgc-cli -p xgc-player -p xgc-editor
if ($LASTEXITCODE) { throw '构建失败' }
$env:XGC_EXPORT_CLI = (Resolve-Path target/debug/xgc.exe).Path
cargo test --locked -p xgc-cli -p xgc-editor --lib --test native_project_check -- game_export --include-ignored
if ($LASTEXITCODE) { throw '独立游戏导出回归失败' }
```

- [命令行回归](../crates/xgc-cli/tests/native_project_check/game_export.rs)从空目录创建工程。检查入口、画质、图标、授权来源、路径与许可说明，并用临时密钥签发。移走源码后复验启动，删掉签名必须失败。还会模拟旧版已改名时进程中断、缺少依赖和混入额外文件。[工程栏测试](../crates/xgc-editor/src/app/hierarchy_tests/project_copy.rs)核对未保存场景、取消与另存后的配置。
- 在仓库根执行一键构建后，运行 `powershell -File tools/test-release.ps1 -Release dist/XGC`。检查模板来源、作者路径和工具包搬迁，筛查模板与示例插件的 VC 运行库依赖。在临时副本中先验证无授权导出被拒，再授权导出 XGame。移走副本中的 `Fox.bin` 后重试应失败。搬迁旧成品并用它的 `--verify` 检查退出码和包摘要。
- 实窗复验使用默认 XGame 入口。停止 Play 后在编辑器中导出，确认提示中的路径可用。带签名的成品另用 [CLI](../docs/user-guide.md#配置与命令行) 生成，使用独立公钥验签。两者分别从 `xgc` 目录执行下列脚本，替换第一项路径，运行环境同[玩家设置](#玩家设置)。[脚本](m3-mouse/scripts/verify_export.py)只需玩家目录，搬迁后将 PATH 限制为系统目录，以不同工作目录和临时用户启动。逐张核对[六语截图](#六语界面)与重启图，后者应显示俄语、互动键 J，演示计数重新从 0 开始。

```powershell
python -B -X utf8 acceptance/m3-mouse/scripts/verify_export.py ../dist/XGame-Windows "../tmp/export-$([guid]::NewGuid().ToString('N'))"
```

**成品边界。** 目录中只有同名 EXE 和 XGPAK。独立程序从空工作目录启动。检查缺包、错配、签发与未签发、同长篡改、截断和多余字节，拒绝覆盖异物并验证中断恢复。见[导出回归](../crates/xgc-cli/tests/native_project_check/game_export.rs)和[发布验收](../../tools/test-release.ps1)。

**独立目标机另验。** 作者交付完整关卡的玩家目录与操作说明。接收端在无源码、Rust 和开发工具的 Windows 上核对来源、字体和依赖，双击启动、过检查点存档、关闭，重开续玩至通关。核对玩家目录内容不变并记录版本、硬件和存档位置。开发机限制 PATH 的试验不能证明此项。

## 画面对照

当前 `xgc gate` 接受原生世界、资产根和独立的参考目录。逐帧参考为 `trace.txt`，截帧参考为 `frame-<帧号>.png`。应先核对项目、程序、图形后端和驱动的身份。参数及退出码见 [CLI 参考](../docs/reference.md)。已有的历史实测与对照报告仅用于追溯，不作为新构建的通过凭证。

## 中档预算

六场景的工作量与上限取自 [XGC 设计基线 `5999f028`](https://github.com/ZC-yycc/XGameEngine/tree/5999f028b578facf2f90500ec2324182918f0021/Docs) §13.1–13.2。中档参考 CPU 为 i5-12400 或 Ryzen 5 5600，GPU 为 RTX 3060 或 RX 6600。使用其他硬件时标明实际型号和驱动，保留原始门槛。表中时间单位为毫秒，所有数值上限均允许相等。

| 场景 | 工作量 | CPU 帧或子段上限 | GPU 帧上限 | 内存上限 | 加载要求 |
|---|---|---:|---:|---:|---|
| [S1 静态城](s1/README.md) | 20 万实例、8 种材质、1 盏方向光、8 盏配置点光、4 级级联阴影、1080p | 6.7 | 11 | 3 GB 显存 | ≤ 300 |
| [S2 物理场](s2/README.md) | 5,000 个动态盒、20,000 个静态盒、60 Hz | 6.7，其中物理 ≤ 4 | 4 | 1 GB | ≤ 200 |
| [S3 骨骼人群](s3/README.md) | 500 个角色，每个 200 根骨骼，2,000 个动画实例 | 6.7，其中动画 ≤ 2 | 10 | 2 GB | ≤ 300 |
| [S4 脚本城](s4/README.md) | 10,000 个使用 Lua 批处理的实体 | 6.7，其中脚本 ≤ 0.5 | 4 | 1 GB | ≤ 200 |
| [S5 流式遍历](s5/README.md#联合复验步骤) | 2 GB 资产、60 秒相机遍历，现行夹具为 2 GiB、3,600 步 | 卡顿 p99 ≤ 4 | 11 | 2 GB | 流式加载全程无内存耗尽 |
| [S6 编辑器](s6/README.md) | 50,000 个实体，操作层级、属性面板和撤销 | UI 帧 ≤ 8 | 4 | 1 GB | ≤ 500 |

1 GB 按 1,000,000,000 B 计算，S5 夹具的 GiB 按 1,073,741,824 B 计算。[S1](city.py)单判进程专用显存采样峰值。其余场景对每个内存采样进程分别取峰值工作集与专用显存采样峰值之和，任一轮超限即失败。显存轮询可能漏掉短峰。S1 当前基准要求一盏方向光和八盏点光全部入槽，见[九灯对照](s1/README.md#九灯对照)。

## 测量与判定

沿用设计基线 §13.3–13.5 的测量条件。用 Release 构建并关闭调试断言，固定驱动、分辨率、电源模式和输入。记录程序、夹具和设备身份，CI 与本机结果分列。先核对实体数、访问次数、哈希或画面，无法证明实际工作量的样本作废。保留 CPU 的 p50、p95、p99、GPU 各通道耗时、绘制次数、分配次数与字节数、峰值内存、加载时长和世界状态哈希。CPU 用单调时钟和采样，GPU 用时间戳查询。缺测项单列。

- **逐轮判定。** [S1](city.py)与 [S5](s5/streaming.py)逐轮检查 p99。S5 的 CPU 区间从固定步入口到场景提交，GPU 取通道之和，另报跨提交跨度与实窗呈现间隔。S1 和 S3 分别对原生项目及发布包逐次检查读盘到首帧，不能用多次启动的中位数抵消超限。
- **按五轮汇总。** [S2、S4](systems.py)、[S3](crowd.py)和 [S6](editor.py)的稳态时间取五轮各自 p99 的中位数，并保留范围。S2、S4 的加载取五轮单次耗时中位数。S6 的 UI 操作和视口 CPU 提交分别检查，打开项目单独计时。上屏延迟另测。
- **改动前后对比。** 同机交替至少五对，报告中位数和区间。相对差异小于 5% 归为噪声，5%–10% 复测，耗时增加超过 10% 判回归。超过预算 5% 须阻断并附对比、解释和复测，超过 10% 须修复或经例外审批。场景绝对上限没有额外宽限。快档配对比较另有更严的复测规则，复测仍超过 1.05 倍即失败。
- **分开验收。** [十项微基准](../bench/README.md)维护各项绝对目标和工作量校验。新增热路径随代码提交基准，连续两版未达标须在[路线图](../../ROADMAP.md)登记并排期。快档回归、同批中档与发布验收各自留存结果。发布复核覆盖低、中、高三档、实机截图与原生项目。离线复核已有记录不能证明本次构建达标。

## 上屏与延迟约定

设计基线 §3.4 的目标是帧首采样输入、同帧仿真并提交，避免呈现排队等待两个刷新周期。[编辑器](../crates/xgc-editor/src/app.rs)请求 `AutoNoVsync`，最大在途帧数请求为 1。播放器的呈现基准为 `Fifo`。采集时核对实际交换链模式、图像数和刷新周期。实测为 `Mailbox` 或 `Immediate` 时按实际模式分组，不能从请求参数推断实测延迟。

[实窗复核](window.py)按同一次提交对齐呈现请求、队列完成和首像素时刻，先校时再逐帧计算上下界。新样本以两个已确认的固定刷新周期为限。若单周期为 16,666,666 ns，耗时下界严格大于 33,333,332 ns 才能确认超限，上界不超过该值才可确认该帧未超限。跨过阈值的区间保留为未定，首像素缺测单列。历史无固定周期的记录仅按最长实测间隔识别明显超限。

`present` 的 CPU 调用时长、相邻输出间隔和 GPU 通道耗时均不能替代同帧请求到首像素的延迟。该区间也不覆盖输入到像素的全程。缺少有效回报时不能推断通过。[连续提交实测](s6/README.md#连续提交与超限复现)与六场景中档分别判定。

## 六场景中档联合验收

**尚无整批达标记录。** [联合入口](matrix.py)串行执行 [S1 静态城](s1/README.md)、[S2 物理场与 S4 脚本城](#物理场与脚本城中档复测)、[S3 骨骼人群](s3/README.md)、[S6 编辑器](s6/README.md)和 [S5 流式遍历](s5/README.md#联合复验步骤)。各场景沿用各自的原始记录、画面核对和[中档预算](#中档预算)。S6 的原生窗口操作归 M3 单独复测。

在健康的 Windows 验收机上准备 Python 3.11 以上、PowerShell 7、离线 Cargo 依赖、带时间戳的硬件显卡、60 Hz 桌面和 WDDM 计数器。先按 [S5 步骤](s5/README.md#联合复验步骤)准备源夹具与至少 31 GiB 副本空间，另留编译和首帧项目所需空间。采集期间独占 GPU，关闭其他构建。故障机先看[恢复采集](s5/README.md#恢复采集)。

在 `xgc/` 下执行。第一条只跑回归。第二条要求新目录，采集完成后自动复核。第三条可在没有 GPU 的机器上独立复核，复制目录时须保持原始字节和相对路径。

```powershell
python -B -X utf8 acceptance/test_matrix.py
python -B -X utf8 acceptance/matrix.py --capture ../tmp/xgc-mid
python -B -X utf8 acceptance/matrix.py ../tmp/xgc-mid
```

- 开始前只查 S5 源目录文件名和总大小。先构建九份 Release 测试程序和打包 CLI，按[程序校验约定](s5/README.md#启动校验)持有十个只共享读的句柄，最后一组退出后复核。S1 和 S3 用同一播放器与打包工具。
- S2 与 S4 交错运行，25 个计时进程和 10 个显存采集进程逐个记起止时刻、程序和日志摘要。S1 用首帧完成和末次夹具创建时刻约束整组，S3 用首帧完成及稳态进程时刻，S6 用项目创建时刻。S5 的 15 个进程还须与联合批号一致。五组按顺序执行，不能重叠。
- 每组封存其原始文件清单。进程失败立即停止，保留此前文件，禁止补跑替换。全部采集完才写 `matrix.json`。该清单只供交叉核对，超预算的完整批次也可以有清单。复核重新计算每组指标，拒绝日志替换、混用构建、适配器或驱动不同、任一场景未通过。只有联合复核退出 0 才表示中档同批通过。

### 联合复核的原始记录

[联合入口](matrix.py)逐组比对相对路径，每份原件只从磁盘读取一次。算出的 SHA-256 必须和批次清单一致，报错会列出路径及预期和实读摘要。复核器用通过校验的原文在内存中建立只读 ZIP，画面、进程和预算检查都从中读取。每次只保留当前组的记录，S5 的 15 份资产副本不进入内存。清单和组内文件须为普通文件，拒绝符号链接、Windows 联接及空目录。

旧复核器核对摘要后重新打开原件，第二次读到的内容可能不同。[联合回归](test_matrix.py)将一份超限的 S4 工作集记录写入测试批次并更新摘要，在复算前换回达标原件。过去该批次会通过，现在首次复核仍报工作集超限，再次复核报摘要不符。

### 六场景离线包

没有 Rust 和仓库的验收机可使用[独立构建任务](../../.github/workflows/xgc-m5.yml)的 `xgc-m5-kit-<提交号>` 产物。入口和相关测试修改后在 master 构建，其他提交可手动触发。构建任务使用上面的[同一份程序清单](series.py)。另一台 Windows 运行器不检出仓库，校验 ZIP 后执行准备步骤，保留 `xgc-m5-preparation-<运行编号>`。也可在构建机的 `xgc/` 下执行 `python -I -B -X utf8 acceptance/portable.py --build XGC-M5.zip`，单独记录它打印的 SHA-256。

#### 接收机操作

先确认机器健康。使用 Windows x64、Python 3.11 以上、PowerShell 7，保持可写的临时目录。先取出产物内的 `XGC-M5.zip`，核对它与构建摘要中的 SHA-256，再解压到全新目录。以下命令在含 `bin` 和 `acceptance` 的解压目录内执行。工作目录与解压目录分开，使用短路径，下面以 `D:\M5\run01` 为例。工作卷需为 2 GiB 源夹具、15 份独立副本、其他场景和记录预留空间，建议至少 40 GiB。

```powershell
python -I -B -X utf8 acceptance/portable.py --prepare D:\M5\run01
python -I -B -X utf8 acceptance/portable.py --capture D:\M5\run01
python -I -B -X utf8 acceptance/portable.py --verify D:\M5\run01\evidence
```

1. 准备只用 CPU。核对六场景的十份程序、额外一份 S5 对照程序、脚本和参考文件，枚举测试入口。执行 CLI 体检、S2 和 S4 的三个 CPU 用例，再从两份新复制的 S5 程序各运行一次帧表列检查。在工作目录的 `tmp/xgc-s5` 生成 128 个分区并检查整套源文件指纹。成功后写 `ready.json`。这一步不判定性能达标。
2. 采集要求独占支持时间戳的硬件显卡、1920×1080 的 60 Hz 桌面和 WDDM 专用显存计数器。程序由准备时的清单固定，使用同一套六场景联合采集和预算。S5 的 15 份副本仍在启动各自进程前用无缓冲复制新建，避免提前预热。S1 仍检查既有参考图像哈希，换显卡或驱动出现差异时保留失败原件。
3. 采集完成时自动复核。第三条命令可用同一离线包单独复核搬走的 `evidence` 目录，拒绝其他构建的程序摘要。只有复核退出 0 才表示同批通过。中断或超限时保留现场，复测另起工作目录。

#### S5 首次启动对照

单独检验提前编译对首次可见帧的影响。在同一台健康机器、同一工作卷上准备另一个空目录，预留至少 24 GiB，使用 60 Hz 实窗和支持时间戳的硬件显卡。以下三条命令独立于六场景验收。最后一条也能复核复制到其他机器的完整 `startup` 目录。

```powershell
python -I -B -X utf8 acceptance/portable.py --prepare D:\M5\first01
python -I -B -X utf8 acceptance/portable.py --startup D:\M5\first01
python -I -B -X utf8 acceptance/portable.py --verify-startup D:\M5\first01\startup
```

构建时，A 使用同一提交的临时源码副本，只让提前抵达的模型走渲染器已有的按需编译路径。B 直接使用六场景的 `streaming.exe`。两侧共享锁定依赖和编译器。采集按 AB、BA、AB、BA、AB 交替，每次用独立文件名复制并核对程序，以无缓冲方式新建 2 GiB 资产副本，不清驱动缓存。中断时保留现场，在新的工作目录重做五对。

复核时核对同一批号、十份不重叠的进程记录、程序摘要、同卷独立文件身份、原始日志和逐帧数据。候选五轮均需满足原预算，首区预取等待均为零，首次可见提交和启动到首次读回的中位数均需低于对照。通过只说明本次启动对照符合要求，不能补入六场景联合批次。

### 本轮核对

2026-12-28 用 [S1](s1/evidence/city-20261228.zip)、[S2](s2/evidence/geometry-20261226/)、[S3](s3/evidence/crowd-20261228/)、[S4](s4/evidence/geometry-20261226/) 和 [S6](s6/evidence/editor-20261228/) 原件分别复核。五个场景的适配器均为 RTX 2060、Vulkan、610.88。S1 播放器摘要前缀为 `3523e29d`，S3 为 `5e54bf8b`，交叉核对拒绝合并。另有 [S5 首批实测](s5/README.md#2026-12-28-联合实测与分区-67)缺一份显存收据，机械盘离屏五轮超限。

旧 S2/S4 复核在把首轮日志复制为第二轮后仍通过，CPU、GPU 和显存三种记录均可复现。现在五轮须提供各自的原始进程记录。联合回归复用 S2/S4 的 35 份实测原文，并分别用 S1、S3、S6 归档验证复算和混批拒绝。[S5 回归](s5/test_streaming.py)逆序放入五轮收据和首轮原表，离屏首轮 p99 仍为 194.8854 ms，超过 4 ms 预算。托管 CI 另跑各场景离线复核。故障机未执行六场景整批采集。

## 物理场与脚本城中档复测

[S2 物理场](s2/README.md#2026-12-26-带几何的中档复测)和 [S4 脚本城](s4/README.md#2026-12-26-带几何的中档复测)共用[五轮采集和复核脚本](systems.py)。在 `xgc/` 目录执行，采集要求 Windows、PowerShell 7、已缓存的 Cargo 依赖、支持时间戳的硬件显卡与 WDDM 进程计数器。不要并行编译或计量其他程序。采集目录必须尚未创建，进程失败时保留现场。

```powershell
python -B -X utf8 acceptance/systems.py --capture ../tmp/systems-mid
python -B -X utf8 acceptance/systems.py ../tmp/systems-mid
python -B -X utf8 acceptance/systems.py
```

最后一行在托管 CI 上复核仓库收据。前两行供验收机生成与复查新结果。每轮三个 CPU 测试、两个 GPU 测试，另起两个进程监测内存。每个指标取五轮 p99 中位，加载取五轮单次耗时的中位，内存按五轮最大值判定。每轮须有唯一成功结果，工作量、末态哈希、分位顺序和适配器均须一致。同一夹具的十次 GPU 运行逐次核对画面哈希。另有[故障注入回归](test_systems.py)验证缺测、画面不一致、无效采样和预算超限。

原 CPU 场景保留无网格的运行方式。[离屏测量](../crates/xgc-host/tests/system_gpu.rs)逐步读取同一套夹具的运行结果，独立构造只用于绘制的视图。使用 1920×1080、1× MSAA、环境光，每帧一次实例化绘制，自带清屏，随后做色调映射。设备时间戳分别统计两个通道，相加作为 GPU 预算值，另列从首个通道开始到末通道结束的跨度。两项均排除 CPU 组装、读回和窗口呈现。世界哈希与覆盖像素同时校验，避免空场景计时。

内存探针在计时之外运行。[进程内计数](../tests/support/process_memory.rs)直接读取 Windows 自进程峰值工作集。[外部轮询](measure-memory.ps1)按 PID 汇总同一时刻各适配器的专用显存并观测工作集到进程结束。两项各自取峰后相加，以十进制 1 GB 判定。专用显存仅代表采样峰值，间隔内的瞬时尖峰无法排除。

2026-12-26 本机使用 i7-10700、RTX 2060、驱动 610.88、Vulkan、Rust 1.98.1 MSVC Release。早期自动采集第二轮的 Windows PowerShell 工作集子进程在 `clr.dll` 中异常退出。脱离解释器搜索路径可复现工作集缺失。S1 至 S6 共用原 S6 的进程内查询后重新完成整组采集，归档只用修复后的一组。
