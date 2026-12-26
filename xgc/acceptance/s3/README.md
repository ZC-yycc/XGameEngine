# S3 Crowd 收据

S3 夹具保持 500 个同屏角色、每角色 200 个有效骨骼、2,000 个动画实例、1920×1080、MSAA 1×、Release 和单测试线程。每轮预热 24 步、采样 120 步，使用生产 `ScriptedRunner` 与 `Renderer`。角色仍逐条绘制，画面逐角色控制试验保持不变。

## 原生项目与发布包首帧

2026-12-26 本机按设计 §13.2 完成 S3 分项复验。下文分别记录逐角色姿态、完整固定步、GPU 与进程内存。此处沿用 [S1 的首帧边界](../../crates/xgc-player/src/project_load.rs)，从首次探测项目路径到首个固定步的实际渲染及 GPU 队列完成。每轮启动新的 Release 播放器测试进程，独立创建设备，交替交换两种输入的先后顺序。设备初始化和回读分别计时，未主动清空系统文件或驱动缓存。没有计入桌面窗口呈现。

| 入口 | 加载就绪中位 ms | 读盘到首帧五轮 ms | 中位 ms | 含设备初始化中位 ms | 300 ms 预算内 |
|---|---:|---|---:|---:|---:|
| 原生 | 7.844 | 41.774 / 39.847 / 41.930 / 41.099 / 43.307 | 41.774 | 462.162 | 5/5 |
| XGCB v9 | 8.796 | 41.790 / 41.151 / 41.459 / 41.582 / 41.787 | 41.582 | 459.320 | 5/5 |

[生成进程](../../crates/xgc-player/src/crowd_load.rs)与宿主基准共用[角色夹具](../../crates/xgc-host/tests/crowd/fixture.rs)，检查四段剪辑均驱动全部 200 个关节，直接从内存世界推进首步并生成[独立参考](evidence/shared-load-20261226/source.json)。实测时播放器从清单打开世界，解析 `Models` 搜索路径，提交 500 条主绘制。十次都上传一份 GPU 蒙皮网格，首步世界为 `da5001a0716bf134`，画面为 `603ef47da4c96cb6`。glTF 和外部缓冲的[文件摘要](evidence/shared-load-20261226/inputs.json)打包前后一致。启动脚本检查唯一成功结果、场景规模、输入类型、分段计时与预算，子进程失败仍保留整轮记录。

在 `xgc/` 复核[全部十次原始结果](evidence/shared-load-20261226/)或重新采集。生成和采集目录须未被使用，避免覆盖旧记录。CLI 只负责打包。

```powershell
python -B -X utf8 acceptance/test_cold.py
python -B -X utf8 acceptance/cold.py --crowd acceptance/s3/evidence/shared-load-20261226
$env:CARGO_INCREMENTAL = '0'
cargo build --locked --offline -p xgc-cli
$build = cargo test --locked --offline --release -p xgc-player --lib --no-run --message-format=json
$exe = ($build | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.target.name -eq 'xgc_player' -and $_.executable }).executable
python -B -X utf8 acceptance/cold.py --crowd ../tmp/s3-cold/fixtures --player-test $exe --prepare ./target/debug/xgc.exe
python -B -X utf8 acceptance/cold.py --crowd ../tmp/s3-cold/results --player-test $exe --capture ../tmp/s3-cold/fixtures
```

## 同机交替复测

为排除先跑完旧版再跑新版的顺序影响，按设计 §13.4 用 `bce3f3d` 和 `16742b7` 的两份 Release 可执行文件分别代表改前与改后，在同一验收机串行执行五对。奇数轮先旧后新，偶数轮先新后旧。下表为 p99 的五轮中位与范围，单位 ms。十份[原始日志](evidence/paired-20261226/)均通过角色规模、六张画面与三段世界哈希核对。比较新旧版本采用这组交替结果，首轮独立计量保留在下节。

| 指标 | 改前中位 | 改前范围 | 改后中位 | 改后范围 |
|---|---:|---:|---:|---:|
| 逐角色独立姿态采样 | 12.039 | 11.802–12.389 | 1.003 | 0.981–1.046 |
| 固定步至提交 | 5.685 | 5.608–5.827 | 4.695 | 4.533–4.753 |
| 三个 GPU pass 之和 | 1.318 | 1.035–1.432 | 1.081 | 1.046–1.227 |

## 逐角色姿态验收

2026-12-26 在下节同机、同一角色夹具与循环上复测。仍逐个调用 500 次生产 `AnimationSampler::sample`，每帧采样 100,000 个关节。五个独立 Release 进程的 p99 如下，单位 ms。原始数据见[逐轮日志](evidence/translation-20261226/)。

| 指标 | 第 1 轮 | 第 2 轮 | 第 3 轮 | 第 4 轮 | 第 5 轮 | 改前中位 | 改后中位 | 预算 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 逐角色独立姿态采样 | 0.958 | 0.997 | 0.984 | 0.978 | 1.068 | 12.129 | 0.984 | 2 |
| 固定步至提交 | 4.956 | 4.698 | 4.575 | 4.724 | 4.638 | 5.853 | 4.698 | 6.7 |
| 三个 GPU pass 之和 | 1.393 | 1.077 | 1.061 | 1.047 | 1.082 | 1.401 | 1.077 | 10 |

另行采样的三轮[进程内存](evidence/translation-20261226/memory-1.json)合计峰值分别为 419,426,304、[419,258,368](evidence/translation-20261226/memory-2.json)、[419,688,448](evidence/translation-20261226/memory-3.json) B。三轮显存采样峰值均为 118,931,456 B。八轮的暖态、逐角色画面对照及世界哈希与基线全部一致。

[采样实现](../../crates/xgc-render/src/glb/animation/translation.rs)将同时间轴、节点从零连续、仅 LINEAR 平移的通道转置成按帧连续的只读表。S3 每份共享模型增加 28,800 B 关键帧数据，计入网格缓存。各层按自己的时钟定位，按原顺序插值，缺轨尾节点取绑定平移。任一层需要遮罩、淡入或叠加等通用行为时，从基础层重算，防止半成品被重复混合。通道通过 `AnimationClip::channels()` 只读访问，防止外部就地改键导致帧表失效。[回归](../../crates/xgc-render/src/glb/animation/translation_tests.rs)逐位对照普通采样，覆盖重复与越界关节、循环边界、尾节点和混合层。

## 逐角色采样基线与进程内存

2026-12-26 在 `99b3417` 上使用 RTX 2060、610.88、Vulkan。五个独立进程启用 GPU 时间戳，未并行轮询显存。下表为 p99，单位 ms，逐轮日志见 [base-1 至 base-5](evidence/20261226/)。

| 指标 | 第 1 轮 | 第 2 轮 | 第 3 轮 | 第 4 轮 | 第 5 轮 | 中位 | 预算 |
|---|---:|---:|---:|---:|---:|---:|---:|
| 固定步至提交 | 5.782 | 5.889 | 5.853 | 5.832 | 5.986 | 5.853 | 6.7 |
| 三个 GPU pass 之和 | 1.383 | 1.469 | 1.457 | 1.319 | 1.401 | 1.401 | 10 |
| 逐角色独立姿态采样 | 12.394 | 11.979 | 11.851 | 12.129 | 15.586 | 12.129 | 2 |

另启三个进程运行[共用采样脚本](../measure-memory.ps1)。按 PID 汇总同一时刻所有适配器的 WDDM 专用显存。工作集取基准内读数和外层进程峰值读数的较大值。S3 只有总内存预算，按两个峰值之和与 2,000,000,000 B 比较。轮询可能遗漏采样间的短峰。下列收据保留子进程日志与显存变化序列，子进程自身未测显存，计时结论只取上表。

| 原始记录 | 非零采样 | 最长间隔 ms | 工作集 B | 专用显存 B | 合计 B |
|---|---:|---:|---:|---:|---:|
| [1](evidence/20261226/memory-1.json) | 243 | 36 | 300429312 | 118931456 | 419360768 |
| [2](evidence/20261226/memory-2.json) | 243 | 32 | 300351488 | 118931456 | 419282944 |
| [3](evidence/20261226/memory-3.json) | 237 | 32 | 300666880 | 118931456 | 419598336 |

八轮均核对了每帧 100,000 个关节、500 次主蒙皮绘制、暖态图 `e3d4bea8181935aa`、五张逐角色对照图及三段世界哈希。内存子项通过。内存世界的首帧时间不能用于完整项目冷加载验收。

在 `xgc/` 用 PowerShell 7 复跑。独立进程串行运行，机器没有进程专用计数器时显存验收报错。

```powershell
$env:CARGO_INCREMENTAL = '0'
$env:XGC_S3_GPU_TIMESTAMPS = '1'
$build = cargo test --locked --offline --release -p xgc-host --test crowd --no-run --message-format=json
$exe = ($build | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.target.name -eq 'crowd' -and $_.executable }).executable
1..5 | ForEach-Object {
    & $exe crowd_500x200 --exact --ignored --nocapture --test-threads=1
    if ($LASTEXITCODE) { throw 'S3 基准失败' }
}
1..3 | ForEach-Object { ./acceptance/measure-memory.ps1 -Executable $exe -Crowd }
```

## 2026-12-21 复跑

```powershell
Set-Location xgc
$env:CARGO_INCREMENTAL = '0'
$env:RUST_TEST_THREADS = '1'
cargo test --locked --offline -j 2 --release -p xgc-host --test crowd -- --ignored --nocapture --test-threads=1
```

三轮原始日志位于 [`tmp/xgc-goal-1221/s3-final/`](../../tmp/xgc-goal-1221/s3-final/)。

| 日志 | SHA-256 |
|---|---|
| round-1.log | `85e4d5029270a1b596c311901f58a16a10ea9fb73686a83678ce2f574530b403` |
| round-2.log | `1ac3e441b1d9ae076dff19a868ea41521159beacbd160babb19857f486ff5151` |
| round-3.log | `a0a53950ca5d54c512e5951c6fd02ab0bf64cb79e650d6de49a9687fe06441ce` |

## 三轮中位收据

| 项目 | 中位 p50 / p95 / p99 ms | 门槛 |
|---|---:|---:|
| 宿主固定步 | 5.014 / 5.098 / 5.188 | ≤ 6.7 ms |
| 渲染入口到提交返回 | 5.608 / 5.793 / 6.014 | ≤ 6.7 ms |
| 固定步到提交返回 | 10.637 / 10.823 / 11.076 | ≤ 6.7 ms |
| 姿态采样隔离旧口径 | 19.824 / 20.259 / 20.384 | ≤ 2.0 ms |
| 首帧到读回围栏 | 33.148 / — / — | ≤ 300 ms |

该轮生产渲染入口已经低于 6.7 ms，宿主固定步也低于该门槛。完整固定步到提交仍超过 6.7 ms，现有隔离姿态采样诊断仍使用逐角色独立采样口径，未达到 2 ms。GPU pass 时间戳、进程独占显存和冷项目加载还没有正式收据，因此 S3 整体仍保持开放。

## 本轮代码收口

- `AnimationSet` 增加可复用局部姿态 / 全局矩阵暂存区，层混合不再为每个角色创建中间 Vec。
- 同一帧输入完全相同的角色共享一次姿态求解，实体仍各自保有最终矩阵，状态哈希和六条角色画面控制均保持原值。
- palette 按姿态组复用，同组只做一次 256 槽转码。蒙皮 GPU 绘制仍为 500 条逻辑 draw，没有缩小角色或骨骼规模。
- 蒙皮 uniform 暂存区在完整槽覆盖时跳过整张 palette 的重复清零，GPU 缓冲和绑定组继续跨帧复用。
- GPU 姿态分流元数据在动画解析后刷新，避免迁移动画错误落入 CPU 形变路径。

分配窗口的渲染线程中位为 **4,917 次 / 1,543,871 B**，进程峰值工作集约 **270.2 MB**。暖态画面哈希 `e3d4bea8181935aa`，五条控制画面哈希和逐角色变化记录见原始日志。

本收据不把已通过的渲染入口子项写成 S3 总体通过。GPU、显存、完整 CPU 帧和动画隔离门槛仍需后续独立验收。

## 2026-12-22 GPU 时间戳探针

在同一 500×200 夹具上启用 `XGC_S3_GPU_TIMESTAMPS=1`，并将生产蒙皮 pass 接入已有时间戳接口。单轮 Release / RTX 2060 / Vulkan 复测得到 `xgc-skin-pass` p99 **0.870 ms**、tone-map p99 **0.051 ms**、三 pass 总和 p99 **0.927 ms**、首个 pass 到最后结束 p99 **10.258 ms**。GPU pass 总和低于 10 ms 预算，整帧跨度受清屏、队列和读回路径影响，不能替代完整 CPU 帧门槛。该轮仍显示固定步到提交 p99 **35.111 ms**、逐角色姿态采样 p99 **20.619 ms**，S3 整体继续开放。进程峰值工作集为 **311,758,848 B**，仍不是独占显存。完整日志及 SHA-256 见 [`evidence/s3-gpu-timestamps-20261222.log`](evidence/s3-gpu-timestamps-20261222.log) 与 `4479073E06DFEA5BB7516E183C3090648DD04C907B4ED7355F44FF6361A1B2B6`。

## 2026-12-22 无脚本世界快路径复测

`ScriptRuntime::run_frame` 在没有挂载条目且世界没有 `Script` 组件时，保留时间倍率推进和输入边沿清理，跳过无用的 `ScriptView` 全世界扫描。该条件只影响空脚本世界，存在脚本组件或挂载条目时仍走完整路径。新增回归覆盖时间倍率和按键边沿。

当前 500 角色、每角色 200 骨骼、2,000 动画实例夹具以 Release、单线程、五个独立轮次复测。固定步到提交 p99 为 **5.819 / 6.013 / 6.052 / 5.729 / 5.755 ms**，五轮均低于 6.7 ms。宿主固定步 p99 为 **0.070 / 0.074 / 0.068 / 0.071 / 0.064 ms**，渲染入口到提交 p99 为 **5.759 / 5.952 / 5.986 / 5.690 / 5.692 ms**。终态脚本哈希均为 `4e517021916bf134`，角色、骨骼、动画实例和主蒙皮 draw 数未变。逐角色姿态隔离诊断仍为 **20.242–20.526 ms**，GPU、显存和冷加载门槛仍开放。

原始五轮收据见 [`evidence/s3-empty-runtime-fastpath-20261222.log`](evidence/s3-empty-runtime-fastpath-20261222.log)，SHA-256 为 `2C0A557188EA2FC426E2449A921AD11EDAEDE31175DCBD27F84E98D2433F95E2`。

## 2026-12-22 GPU 时间戳复测

同一快路径夹具启用 `XGC_S3_GPU_TIMESTAMPS=1` 后，五个独立 Release 进程的 `gpu_pass_sum` p99 为
**1.108 / 1.059 / 1.105 / 1.093 / 1.092 ms**，`xgc-skin-pass` p99 为 **1.042 / 0.993 /
1.038 / 1.026 / 1.025 ms**，均低于 10 ms GPU 子预算。终态哈希和角色规模与 CPU 收据一致。
该收据第 3 轮的 CPU fixed-step-to-submit p99 为 6.816 ms，因此 GPU 复测只关闭 GPU pass 子项，
不把 CPU 与 GPU 宣称为同轮全过。进程独占显存和冷加载仍没有正式收据。

原始日志见 [`evidence/s3-empty-runtime-fastpath-gpu-20261222.log`](evidence/s3-empty-runtime-fastpath-gpu-20261222.log)，日志内 `receipt_sha256` 为 `6450273A3B82D62D02C26F100D626DDF326ABEFDCC84A1671E9F696E67A2CF81`。

## 2026-12-22 ordered_globals 复测

`PoseScratch` 的有序父层级路径新增 `ordered_globals` 矩阵列，保留无序拓扑回退，计算顺序和输出哈希不变。当前源码以 Release、RTX 2060、Vulkan、单线程、`WARMUP=24`、`SAMPLES=120` 复跑生产夹具，退出码 0。固定步到提交 p99 **6.739 ms**，渲染入口到提交 p99 **6.666 ms**，宿主固定步 p99 **0.083 ms**，逐角色姿态隔离 p99 **20.174 ms**。暖态画面哈希 `e3d4bea8181935aa`，初始/暖态/终态世界哈希为 `237957b9916bf134`、`c48bae55116bf134`、`4e517021916bf134`。固定步本轮在 6.7 ms 边界上略超，姿态 2 ms 门槛仍明显未达，GPU、独占显存与冷项目加载仍缺正式收据。

原始日志见 [`evidence/s3-ordered-globals-release-20261222.log`](evidence/s3-ordered-globals-release-20261222.log)，SHA-256 为 `262190AD086B6715307EBFE7378C01C465E14D592FA7A67E4BAEE4D7DF44D8C6`。

同一工作树由独立进程再次复跑，入口、整步和宿主固定步 p99 分别为 **6.365 / 6.429 / 0.092 ms**，逐角色姿态隔离 p99 为 **21.501 ms**，暖态画面及三段世界哈希仍一致。原始日志见 [`evidence/s3-ordered-globals-fastpath-20261222.log`](evidence/s3-ordered-globals-fastpath-20261222.log)，SHA-256 为 `392D13A0BAE8116DBE11661AF410FAEBD743A3E3AFE9A37486AA8EA2E6C946DA`。两轮均只支持实现语义和生产渲染入口子项，姿态 2 ms、GPU、独占显存与冷项目加载仍开放。
## 2026-12-22 共享时间轴段定位

动画剪辑在所有 TRS 通道共用严格递增时间轴时，每帧只定位一次关键帧段，通道仍复用原有插值和数据完整性检查。时间轴不一致或包含重复时刻时自动走逐通道路径，避免改变边界语义。新增回归覆盖共享时间轴判定，以及 LINEAR、STEP、CUBICSPLINE 端点和中间采样与原路径逐值一致。

当前源码在同一 500×200 夹具上以 Release、RTX 2060、Vulkan、单线程、预热 24 步、采样 120 步复测。固定步到提交 p99 为 **6.058 ms**，渲染入口到提交 p99 为 **6.001 ms**，宿主固定步 p99 为 **0.077 ms**，首帧完整加载为 **37.914 ms**。暖态画面哈希仍为 `e3d4bea8181935aa`，初始 / 暖态 / 终态世界哈希仍为 `237957b9916bf134` / `c48bae55116bf134` / `4e517021916bf134`。逐角色姿态隔离诊断 p99 为 **19.910 ms**，所以该优化没有改变诊断口径，也不能关闭 2 ms 姿态门槛。GPU、独占显存和冷文件系统加载仍开放。

完整日志见 [`evidence/s3-shared-times-release-20261222.log`](evidence/s3-shared-times-release-20261222.log)，SHA-256 为 `35112531A270F0493768F22DC850E55ABAF7A700EED64E3F4940295516A38D0D`。

## 2026-12-22 可复用姿态采样器复测

独立姿态诊断改用渲染器同源的 `AnimationSampler`，跨角色复用局部 TRS、全局矩阵和输出缓冲。生产姿态语义、逐角色控制画面和世界哈希保持不变。Release、RTX 2060、Vulkan、单线程、预热 24 步、采样 120 步复测中，生产渲染入口 p99 **5.581 ms**，完整固定步到提交 p99 **5.638 ms**，宿主固定步 p99 **0.066 ms**，暖态画面哈希 `e3d4bea8181935aa`，初始 / 暖态 / 终态世界哈希仍为 `237957b9916bf134` / `c48bae55116bf134` / `4e517021916bf134`。

逐角色姿态采样隔离 p99 **12.168 ms**，较此前约 20 ms 有真实下降，但仍超过 2 ms，因此 S3 姿态门槛保持开放。完整日志见 [`evidence/s3-animation-sampler-final-20261222.log`](evidence/s3-animation-sampler-final-20261222.log)，SHA-256 `936D274F9203FF8C1F7D5E931EFC7BE358EA57D1E447EDCF59263C45CA32B643`。GPU、独占显存和冷项目加载仍缺正式收据。
