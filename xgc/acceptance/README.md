# XGC 割接验收参考（CUTOVER 门禁）

这个目录提供 showcase 的逐帧参考 `trace.txt` 和截图参考 `frame-<帧号>.png`。
2026-12-21 材质新增字段的轨迹参考更新与完整快照审计见 [showcase-trace-refresh/README.md](showcase-trace-refresh/README.md)。
[远岸接力](m2-course/README.md)提供三关输入记录及原生、整包播放器的游玩门禁。
M1 第 9 项独立执行 Agent 的干净回执与复跑工具见 [m1/README.md](m1/README.md)；
M3 普通预制体结构 Apply 见 [m3-apply/README.md](m3-apply/README.md)，真实鼠标 Gizmo 拖动与落盘验收见 [m3-mouse/README.md](m3-mouse/README.md)；
M6 独立真实项目与迁移/冻结/发布/回滚演练见 [m6-real/README.md](m6-real/README.md)，旧格式项目源见 [real-project/README.md](real-project/README.md)。
三个独立迁移示例的整包与实窗复验见 [m6-samples/README.md](m6-samples/README.md)，S5 流式基准证据见 [s5/README.md](s5/README.md)。
M4 场景装载失败回滚回归见 [m4-scene-failure/README.md](m4-scene-failure/README.md)。
2026-12-22 工作区库与集成测试收据见 [full-tests-20261222.log](full-tests-20261222.log)，234 个测试目标共 1,230 项通过、0 失败、37 项 ignored，退出码 0。
同日全工作区严格 Clippy 收据见 [clippy-20261222.log](clippy-20261222.log)，`-D warnings` 退出码 0。

在 `xgc/` 下提取冻结标签 `xgame-freeze-2026-12-28` 的只读输入。浅克隆缺少对应提交时先执行 `git fetch origin tag xgame-freeze-2026-12-28`。原生 XGame 项目无需迁移。

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File ../tools/restore-migration-inputs.ps1
cargo run -q -p xgc-cli -- migrate ../tmp/xgc-migration-inputs/XGame/Scenes/showcase.ron ../tmp/showcase.json
cargo run -q -p xgc-cli -- gate ../tmp/showcase.json ../tmp/xgc-migration-inputs/XGame acceptance
```

退出码：`0` 全部通过；`1` 有检查未过（门禁不通过）；`2` 用法 / IO / GPU 错误。

截图判定分两条线：

- **结构性（单通道 ≥8）始终按 `0.5%` 硬判**；
- **总差异默认阈值为 `2%`**。参考指纹与本机完整指纹一致、显式给出总差异阈值或加 `--strict-total` 时，超阈值判为失败。跨 GPU 或驱动版本时，整片 ±1 的舍入差会推高总差异比例，此时默认仅报告该比例。

`env.json` 记录**生成参考图**的 GPU、后端、驱动名称和版本信息。缺少驱动信息或指纹不一致时，总差异仅作诊断。`xgc gpu-env` 可探测 XGC 当前适配器，旧端截图的指纹由下方脚本从实际产图报告写入。

显式覆盖阈值：

```sh
cargo run -q -p xgc-cli -- gate ../tmp/showcase.json ../tmp/xgc-migration-inputs/XGame acceptance 1.5 0.4
```

`trace.txt` 的第 0 帧是「装载后、未步进」的状态；帧号必须从 0 连续递增，
否则门禁直接按配置错误退出（空目录也不能算通过）。

## 在验收机重生成截图

在仓库根目录执行以下命令，指定一个尚不存在的输出目录。`$frozen` 指向冻结标签 `xgame-freeze-2026-12-28` 的独立干净检出目录。

```powershell
powershell -File tools/regenerate-xgc-acceptance.ps1 -FrozenRoot $frozen -OutDir tmp/xgc-acceptance-local
```

脚本迁移独立检出目录中的 showcase 场景、用旧引擎渲染第 1、150、200、300 帧（1280×720），从四次截图报告确认并记录实际适配器。随后使用仓库里的 `trace.txt` 和 `xgc gate --strict-total` 校验。门禁通过后才发布 `showcase.json`、`trace.txt`、`env.json` 和四张 PNG。换机器、GPU 或驱动后，在新目录重跑。

状态轨迹确实发生预期变更时，先用 `xgc trace <世界.json> 150 <资产根>` 生成候选轨迹，核对变化后随代码提交更新 `trace.txt`。

可用这条命令复查本机生成的参考：

```powershell
cargo run --locked --manifest-path xgc/Cargo.toml -p xgc-cli -- gate tmp/xgc-acceptance-local/showcase.json "$frozen/projects/XGame" tmp/xgc-acceptance-local --strict-total
```

## 为什么不在 CI 跑这整条

截图判定要建 wgpu 设备，hosted runner 没有显卡。CI 只跑 `cargo test -p xgc-cli`
里的 `tests/gate.rs`（用 `trace` 参考做通过 / 不通过 / 配置错误三条断言，不碰 GPU）；
完整门禁在带显卡的验收机上本地跑。

## 六场景中档联合验收

**尚无整批达标记录。** [联合入口](matrix.py)串行执行 [S1 静态城](s1/README.md)、[S2 物理场与 S4 脚本城](#物理场与脚本城中档复测)、[S3 骨骼人群](s3/README.md)、[S6 编辑器](s6/README.md)和 [S5 流式遍历](s5/README.md#联合复验步骤)。各场景沿用各自的原始记录、画面核对和[中档预算](../../Docs/引擎框架设计.md#132-预算)。S6 的原生窗口操作归 M3 单独复测。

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
