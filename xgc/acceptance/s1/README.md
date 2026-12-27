# S1 静态城验收

本目录记录 50,000 实例和 200,000 实例高档的 S1 CPU 与 GPU 实测。夹具仍使用生产渲染路径，窗口尺寸为 1920×1080，MSAA 4×，四级 CSM，八盏配置点光中七盏进入渲染灯槽。机器为 RTX 2060、Vulkan、NVIDIA 610.88。

## 2026-12-27 包清单换版复验

[两版发布包与原生项目的首帧对照](../s5/README.md#发布包与原生项目首帧)中，发布包和原生 200k 均在 300 ms 内。原生 50k 在两版首轮均超限，独立复测未复现。下方各批次保留各自的测量结果。

## 2026-12-26 磁盘加载与首帧

### 与 S3 共用播放器首帧计时

12 月 26 日将读盘、建世界、固定步、渲染提交与 GPU 等待统一到[同一播放器测试入口](../../crates/xgc-player/src/project_load.rs)。原有八个输入文件逐个核对 SHA-256 一致。50k 原生 / 发布包五轮中位 88.920 / 83.971 ms，200k 为 267.956 / 268.280 ms，20 次中最长 281.331 ms。运行 `python -B -X utf8 acceptance/cold.py acceptance/s1/evidence/shared-load-20261226` 可复核[逐轮记录](evidence/shared-load-20261226/)。

## 读盘与建列重叠

**50k 和 200k 的原生项目、发布包均在 300 ms 内完成首帧，各通过 5/5。** [20 份独立 Release 进程记录](evidence/overlap-20261226/columns/)均匹配世界与像素哈希、主通道与四级阴影提交数。[八个输入文件](evidence/overlap-20261226/columns/inputs.json)与下方 XGCB v9 的五轮记录逐项同摘要。设备初始化与回读另计，未主动清空系统或驱动缓存。本机的[早期读盘异常](#采集异常与独立读盘对照)原因仍未确认，本轮只验收这台机器上的实测。

| 入口 | 就绪中位数 ms | 首帧中位数 ms | 首帧范围 ms | 通过 |
|---|---:|---:|---:|---:|
| 50k 原生 | 34.77 | 83.77 | 83.24–104.43 | 5/5 |
| 50k 发布包 | 32.82 | 81.09 | 79.14–81.92 | 5/5 |
| 200k 原生 | 146.72 | 288.11 | 286.20–291.42 | 5/5 |
| 200k 发布包 | 125.79 | 255.95 | 253.60–257.64 | 5/5 |

原生项目先选关，在准备宿主时打开登记的世界文件。现在 `read_decode` 只含打开项目和选关，读场景字节计入 `restore_host`。跨版本看从读盘到就绪的 `load` 和含第一次固定步、渲染提交及 GPU 等待的 `to_first_frame`。发布包仍先核验整包。

- [旧入口回归](evidence/overlap-20261226/red.log)在写入首批前读完全部 3,470,211 字节。[分批入口](../../crates/xgc-store/src/world_rows/batch.rs)让读取、解码和建列重叠。2 MiB 起按 128 KiB 寻找候选切点，最多 12 个解码线程，按文件顺序建列。每批须解析成非空实体数组并耗尽输入，外层用借用位置确认被替换的数组确实属于 `payload.entities`。切点无法确认时丢弃暂存列，沿用同一文件句柄和已读原文逐项解析。每个源字节只读一次，仍保留完整原文至校验结束。
- [首次对照](evidence/overlap-20261226/measure/)只改读取和解码，200k 原生 0/5，发布包 2/5。随后同机先跑[改前](evidence/overlap-20261226/before/)再跑[只重叠读盘与解码](evidence/overlap-20261226/after/)，200k 原生首帧中位数从 462.46 ms 降至 300.56 ms，仍有三次超时。发布包分别为 299.03 ms 和 296.17 ms，也有超时。三组复核均返回 1，全量保留。
- 两种入口共用的[列构造](../../crates/xgc-world/src/data.rs)在连续同布局行间复用列位置，按首次出现的原始字段顺序校验。实体 ID 严格递增时只比前一行，首次乱序立即补查全部前缀。[存储层回归](evidence/overlap-20261226/column-tests.log)覆盖组件顺序变化、乱序后的重复 ID、同名字段、任意缩进、深度边界、短读、读盘失败和旧句柄保留。

在 `xgc/` 下运行 `python -B -X utf8 acceptance/cold.py acceptance/s1/evidence/overlap-20261226/columns` 复核。采集方法与下文相同，使用同一组原生项目和 XGCB v9 包。

### XGCB v9 发布包

**50k 两种入口和 200k 发布包五轮全部达标，200k 原生仍为 0/5。** [20 份独立进程记录](evidence/xgcb-20261226/measure/)均匹配参考世界、画面、主通道和四级阴影提交数。读盘到首帧以每轮 300 ms 为限，设备初始化和回读另计，未清空系统或驱动缓存。整组复核返回 1，保留五份超时。

| 入口 | 读取与校验 ms | 恢复与宿主 ms | 就绪 ms | 首帧 ms | 首帧范围 ms | 通过 |
|---|---:|---:|---:|---:|---:|---:|
| 50k 原生 | 17.50 | 59.50 | 79.18 | 128.92 | 127.05–130.57 | 5/5 |
| 50k 发布包 | 11.40 | 28.22 | 39.88 | 87.33 | 85.68–88.41 | 5/5 |
| 200k 原生 | 68.60 | 239.95 | 316.22 | 444.96 | 442.31–450.97 | 0/5 |
| 200k 发布包 | 41.15 | 113.72 | 156.33 | 284.88 | 281.30–288.74 | 5/5 |

除范围与通过次数外各列取五轮中位数。与[分批解码后的 v8 基线](#大型原生世界分批解码)相比，200k 发布包首帧从 399.72 ms 降到 284.88 ms，主要变化在读盘与核验（115.02 → 41.15 ms）和恢复与宿主准备（145.27 → 113.72 ms）。本轮 50k 原生没有复现上一轮首次提交超时。两档[原生输入](evidence/xgcb-20261226/measure/inputs.json)保持不变。

[二进制世界实体行](../../crates/xgc-store/src/binary/rows.rs)在相邻同布局实体间复用字段名和不变值。块首强制写全，限制单个大值的展开倍数。标量和向量的浮点数逐位比较，嵌套值每次完整编码并校验深度。[改前失败](evidence/xgcb-20261226/red.log)和[改后通过](evidence/xgcb-20261226/green.log)覆盖版本、大小、字段顺序、正负零、继承越界与原世界保留。播放器读入时仍校验整包，并拒绝 [v8 包](evidence/xgcb-20261226/v8-reject.log)。旧发布包须从项目重跑 `xgc pack`。

| 世界文件 | v8 字节 | v9 字节 | 减少 |
|---|---:|---:|---:|
| 50k | 24,351,367 | 8,415,594 | 65.44% |
| 200k | 97,401,367 | 33,642,784 | 65.46% |

[逐文件摘要](evidence/xgcb-20261226/packages.json)显示两档都只有世界文件和 `cook.json` 改变。首次打包 50k 成功，200k 进程在发布前以 `0xc0000005` 退出，输出日志为空。随后在独立目录对[打包进程限制核心](evidence/xgcb-20261226/again/exit.log)为 `0xff00`，再用[默认核心](evidence/xgcb-20261226/confirm/exit.log)重做两档。两次完整构建逐文件相同。正式五轮使用默认核心构建的包及默认进程设置。[单次试跑](evidence/xgcb-20261226/probe.log)另存，不混入正式测量。本机曾有[读取不一致](#采集异常与独立读盘对照)，本轮不能代替跨机复验。

在 `xgc/` 下运行 `python -B -X utf8 acceptance/cold.py acceptance/s1/evidence/xgcb-20261226/measure` 复核。重新采集时使用同一原生项目及生成记录，按当前版本重新输出 `pack-50000` 和 `pack-200000`，再运行下文的采集命令。

### 大型原生世界分批解码

**[同一组输入的 20 个独立进程](evidence/parse-20261226/measure/)均匹配世界、画面和提交数，11 次读盘到首帧超出 300 ms。** 两档发布包仍走 XGCB。只改动原生项目的 JSON 解码，未改变磁盘格式。未清空系统和驱动缓存，设备初始化和回读另计。

| 入口 | 读盘到就绪 ms | 渲染提交 ms | 读盘到首帧 ms | 首帧范围 ms | 通过 |
|---|---:|---:|---:|---:|---:|
| 50k 原生 | 80.16 | 44.02 | 131.58 | 127.39–396.38 | 4/5 |
| 50k 发布包 | 66.35 | 41.36 | 117.51 | 114.53–125.17 | 5/5 |
| 200k 原生 | 320.88 | 99.04 | 450.22 | 441.32–465.39 | 0/5 |
| 200k 发布包 | 263.25 | 99.98 | 399.72 | 392.54–410.36 | 0/5 |

各列除范围外取五轮中位数，[场景与清单摘要](evidence/parse-20261226/measure/inputs.json)与上一轮相同。50k 原生[首轮](evidence/parse-20261226/measure/native-50000-1.log)就绪 87.73 ms，首帧渲染提交 302.62 ms，保留这次超时。200k 原生读取与选关 69.79 ms，解码、建列与宿主准备 246.76 ms。200k 发布包的读取与核验 115.02 ms，恢复及宿主准备 145.27 ms。仍按每轮实测判定，复核返回 1。

#### 内存恢复对照

[分段实测](evidence/parse-20261226/restore/)只量已读入内存的原生 JSON 到世界提交。两档交替各三轮独立 Release 进程，改前基于 `29681c6` 加同一计时入口。每个进程先计正式入口，再对相同原文逐行计量调用线程写列的时间，校验两次实体数和世界哈希。表中是第一次正式入口的中位数。第二次的 `outside_push` 包括等待工作线程与调度开销，不能当成所有线程的解码工时。

| 实例 | 改前 ms | 只并行解码 ms | 分离读取与写列 ms | 加入深度及错误顺序校验后 ms |
|---|---:|---:|---:|---:|
| 50k | 166.60 | 82.29 | 60.94 | 59.25 |
| 200k | 668.57 | 331.86 | 242.41 | 240.45 |

本组在 `0475b98` 使用 JSON 解析器逐项切出原始值，最多四个解码线程各复用 128 行，调用线程按原顺序写入暂存列。合法输入允许行内空白、缩进与不同字段顺序。当前实现见[读盘与建列重叠](#读盘与建列重叠)。

- [旧入口](evidence/parse-20261226/red.log)在单行大文件中只报列号。现在额外报告从 1 开始的实体序号。[8,192 实体回归](evidence/parse-20261226/green.log)还检查跨批首错、旧世界与旧句柄。
- 从大数组单独取出实体会重置递归深度，[第 60 层反射列表](evidence/parse-20261226/depth-red.log)曾被误接收。解码时补回外层已经占用的三个容器，和完整文档[按同一深度边界拒绝](evidence/parse-20261226/depth-green.log)。
- [异步读取曾掩盖版本错误](evidence/parse-20261226/order-red.log)。现在所有结果都先经 `checked_payload` 判定，版本和种类优先。合法版本的实体错误按文件顺序报告，不能因后面的语法错误提前停止消费前面已读的半批。[批次边界测试](evidence/parse-20261226/unit.log)覆盖空数组、逆序实体、整批和尾批。

在 `xgc/` 下设置 `XGC_S1_WORLD` 为 50k 或 200k 夹具的 `Scenes/city.json` 路径，然后运行以下命令。分段对照不替代播放器读盘测试。

```powershell
cargo test --release --locked --offline -p xgc-store --lib native_restore_cost -- --ignored --nocapture --test-threads=1
python -B -X utf8 acceptance/cold.py acceptance/s1/evidence/parse-20261226/measure
```

### 首帧提交改造后的重启复验

**重启后复验仅 50k 发布包五轮全部通过。50k 原生首次超时，200k 两种入口均未达标。**

主机运行时间显示两次验证之间发生过系统重启。[重启后的五轮实测](evidence/submit-20261226/reboot/)使用同一 Release 程序与同一组文件。复核确认 20 个进程的世界、画面和提交数全部匹配，11 个进程超过 300 ms，退出 1。设备初始化和回读另计。

| 入口 | 首帧中位数 ms | 首帧最大值 ms | 通过 |
|---|---:|---:|---:|
| 50k 原生 | 234.41 | 1672.15 | 4/5 |
| 50k 发布包 | 119.80 | 135.40 | 5/5 |
| 200k 原生 | 882.34 | 2403.75 | 0/5 |
| 200k 发布包 | 409.99 | 423.05 | 0/5 |

两档原生项目的最大值均出现在重启后本组首次打开时，打开项目、选关与读取场景合计分别用去 640.64 ms 和 1,363.24 ms。此前已跑过两档发布包的冒烟，未主动清空系统或驱动缓存，不能直接用两种入口的首轮差值衡量格式开销。[随后独立读取的 20 对文件](evidence/submit-20261226/reboot/reboot-pairs.json)均逐字节一致，全部匹配原始 SHA-256。先前间歇性异常的原因仍未确定。复核用 `python -B -X utf8 acceptance/cold.py acceptance/s1/evidence/submit-20261226/reboot`。

### 重启前三组诊断

重启前 50k 两种入口各 15 次在 300 ms 内。200k 原生项目与发布包均未达标。三组冷加载各有一次异常，整组均未通过。

使用上轮[相同输入](evidence/rows-20261226/saved/inputs.json)，保留原始场景、发布包与画质。采集分[第一组](evidence/submit-20261226/run-1/)、[第二组](evidence/submit-20261226/run-2/)、[第三组](evidence/submit-20261226/run-3/)，每组五轮共 20 个独立 Release 进程。设备初始化与回读另计，未清空系统或驱动缓存。各组结束后核对的八个输入文件摘要与上轮一致。

| 入口 | 可核对 / 总数 | 300 ms 内 / 总数 | 上轮首帧 ms | 本轮就绪 ms | 本轮渲染提交 ms | 本轮首帧 ms | 本轮首帧范围 ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| 50k 原生 | 15/15 | 15/15 | 275.38 | 185.49 | 42.15 | 235.18 | 233.85–246.41 |
| 50k 发布包 | 15/15 | 15/15 | 144.89 | 68.46 | 43.18 | 119.24 | 116.86–130.10 |
| 200k 原生 | 14/15 | 0/15 | 1001.40 | 740.19 | 101.54 | 877.64 | 862.77–914.81 |
| 200k 发布包 | 13/15 | 0/15 | 534.33 | 269.88 | 100.15 | 401.54 | 391.92–420.41 |

时间列除范围外取中位数。本轮只对世界和画面哈希、主通道与四级阴影提交数均与离屏基线相同的进程计算用时。异常计入失败，未补样。200k 原生的解码、建列与宿主初始化仍需 657.48 ms。200k 发布包读取与核验 115.64 ms，解码、建列与宿主初始化 146.47 ms。整包核验保留，加载就绪后还要执行第一步、配置、渲染和 GPU 等待。

### 采集异常与独立读盘对照

- 第一组 200k 发布包第 4 次[进程退出](evidence/submit-20261226/run-1/failures.json)，退出码 `0xc0000005`。第二组同档第 3 次[文件校验失败](evidence/submit-20261226/run-2/pack-200000-3.log)。第三组 200k 原生第 4 次[世界哈希一致、画面哈希不符](evidence/submit-20261226/run-3/native-200000-4.log)。这三组测量都使用默认进程亲和性。
- 独立 Python 进程用 `Path.read_bytes()` 对两档原生场景与发布包世界文件各做五对连续读取，每对保留两个字节串，比对内容和各自 SHA-256。[20 对记录](evidence/submit-20261226/input-pairs.json)中 19 对均匹配。200k XGCB 第三对的首个差异在从零起算的偏移 8,050,580，先读到 15，再读到 7，后一次匹配归档摘要。该现象可在引擎之外复现，原因未定位，无法据此断定所有异常同源。换稳定环境后需重新验收。
- [此前中断的六次采集](evidence/submit-20261226/interrupted/)没有混入统计，其中第 3、5 次仅对采集进程指定了处理器掩码 `0x00ff`、`0x0f00`，仍有异常。[失败用例](evidence/submit-20261226/capture-red.log)证明原采集器在首次失败时中断。[修复后](evidence/submit-20261226/capture-green.log)按计划执行剩余进程，失败清单写入 `failures.json`，采集与离线复核都拒绝放行。
- 在 `xgc/` 下运行 `python -B -X utf8 acceptance/test_cold.py` 验证采集器。执行 `python -B -X utf8 acceptance/cold.py acceptance/s1/evidence/submit-20261226/run-1` 复核第一组，另两组替换为 `run-2`、`run-3`。三组都应返回非零。

### 首帧渲染提交对照

在同机 Release 的 [12 份首帧记录](evidence/submit-20261226/render/)中，改前为 `8b57614` 加相同的计数器，改后使用本轮渲染器。两边各按 50k、200k 顺序交替三轮。下表各列均取三轮中位数。首帧从已有世界进入渲染器计到提交返回，不含读盘和 GPU 等待。分配只计调用线程在该区间内的累计申请量，含扩容，不代表显存或进程峰值。

| 实例 | 首帧提交 ms（改前 → 改后） | 分配次数 | 申请字节 |
|---|---:|---:|---:|
| 50k | 66.98 → 38.65 | 168,632 → 18,614 | 72,708,177 → 31,974,485 |
| 200k | 211.12 → 103.22 | 618,643 → 18,623 | 272,197,881 → 112,461,245 |

- 绘制列表在抽取时共享同名模型与材质，列表不借用世界。4,096 项、3 个模型名、8 个材质名的[改前](evidence/submit-20261226/before-names.log)与[改后](evidence/submit-20261226/after-names.log)分配次数为 8,194 与 15。主通道按组保存引用，阴影按原始连续槽号保存批次，GPU 蒙皮仍独占槽位。
- 方向光拟合复用[全部静态分组的包围盒](evidence/submit-20261226/bounds-green.log)，包含相机外的物体。模型含形变目标时必须逐项判定权重。混合权重 0、1、0 的[旧路径](evidence/submit-20261226/morph-red.log)将三项都画成静态网格，[修复后](evidence/submit-20261226/morph-green.log)主通道两次绘制、四级阴影共十二次，中心像素恢复背景。
- 两档首帧记录中的场景、画面、灯光对照像素数和提交量都与离屏基线一致。首帧对照只预热 3 帧，另按 100 帧预热、20 帧时间戳采样复验 200k。初次执行有[一次中断](evidence/submit-20261226/interrupted-warm.log)，补跑后的[第五份记录](evidence/submit-20261226/initial/warm-5.log)在渲染前已出现世界哈希差异，画面哈希相同，原因未确定。该组不通过。保留[初次记录](evidence/submit-20261226/initial/)，同一可执行文件整组重跑的五轮均匹配，七个 pass 总和 p99 为 4.76–5.08 ms，首尾跨度 p99 为 5.50–5.82 ms。

在 `xgc/` 下运行 `python -B -X utf8 acceptance/s1/submit.py acceptance/s1/evidence/submit-20261226/render` 可复核首帧与预热组。采集使用下文离屏测试命令，首帧对照设置 `XGC_S1_WARMUP=3` 和 `XGC_S1_SAMPLES=20`，两档均开启 GPU 时间戳。计数回归用 `cargo test --locked --release -p xgc-render --test static_city repeated_model_and_material_names_do_not_allocate_per_instance -- --nocapture`。

### 逐行恢复基线

**提交 `8b57614` 的保存器生成的 50k 原生项目与发布包各五轮均在 300 ms 内。200k 两种入口各五轮均超预算。** 正式结果取自[重新生成和打包](evidence/rows-20261226/fixtures/)后的 [20 个独立进程](evidence/rows-20261226/saved/)，逐轮判定，复核退出 1。设备初始化与回读另计，未清空系统和驱动缓存。所有进程的世界、画面、主通道和阴影提交量与离屏基线一致。

| 入口 | 上轮首帧 | 仅改读取首帧 | 逐行恢复就绪 | 逐行恢复首帧 | 逐行恢复首帧范围 | 含设备初始化到首帧 |
|---|---:|---:|---:|---:|---:|---:|
| 50k 原生 | 537.20 | 402.27 | 187.73 | 275.38 | 256.60–289.99 | 697.05 |
| 50k 发布包 | 243.50 | 141.92 | 69.44 | 144.89 | 141.27–170.02 | 575.52 |
| 200k 原生 | 2103.34 | 1509.34 | 752.58 | 1001.40 | 980.89–1046.25 | 1428.37 |
| 200k 发布包 | 895.18 | 513.64 | 280.44 | 534.33 | 508.83–554.58 | 977.77 |

单位 ms，除范围外均为五轮中位数。[上轮](evidence/cold-20261226/after/)与[仅改读取](evidence/rows-20261226/original/)使用完全相同的输入。[该轮输入](evidence/rows-20261226/saved/inputs.json)中，原生 JSON 从 176,361,223 / 705,568,532 B 降到 50,956,719 / 203,964,028 B。两档项目清单、发布清单、XGCB 的 SHA-256 均与上轮相同。原缩进文件仍能加载，不会在打开时改写。50k 原生验收只覆盖按提交 `8b57614` 的保存器排版的项目。

200k 原生项目的解码、建列与宿主初始化中位数为 659.50 ms。200k 发布包的读取与核验中位数为 119.19 ms，解码、建列与宿主初始化为 154.35 ms，首帧渲染提交另需 231.84 ms。就绪耗时不包含第一步和渲染，不能据此通过预算。

### 首次磁盘加载基线

提交 `4123119` 首次测量时，只有 50k 发布包五轮均在 300 ms 内。[框架设计 §13.2](../../../Docs/引擎框架设计.md#132-预算)给定加载上限。本次把「加载就绪」和「读盘到首帧」同时列出，用后者逐轮判定。全组 20 次有 15 次超限，复核脚本退出 1。

[播放器测试](../../crates/xgc-player/src/static_city_load.rs)在独立进程打开 `project.xgc` 或 `cook.json`，与窗口共用选关、读取、恢复和宿主初始化。计时从首次探测项目路径开始。「就绪」包含读取、反序列化、整包核验、构造世界、输入与脚本宿主准备、释放中间文档。「首帧」再加首个固定步、创建 1080p 目标、应用项目画质、`render_game` 提交和等待 GPU 队列完成。每次都是新设备和空进程缓存。未清空操作系统文件缓存或驱动缓存，不能推断机器重启后的用时。设备初始化、回读分别计时，窗口呈现见下一节。

| 入口 | 改前首帧 | 改后就绪 | 改后首帧 | 改后首帧范围 | 含设备初始化到首帧 |
|---|---:|---:|---:|---:|---:|
| 50k 原生 | 657.79 | 464.09 | 537.20 | 535.61–779.06 | 970.97 |
| 50k 发布包 | 389.88 | 167.29 | 243.50 | 239.13–257.46 | 669.43 |
| 200k 原生 | 2628.25 | 1870.08 | 2103.34 | 2072.66–2115.70 | 2531.39 |
| 200k 发布包 | 1492.45 | 667.05 | 895.18 | 880.73–899.93 | 1316.72 |

表中单位 ms，除范围外取各列中位数。改前基于 `2660a30` 加同一测量入口，跑两轮。改后跑五轮，保留 50k 原生首轮渲染耗时 312.74 ms 的样本。[生成和打包日志](evidence/cold-20261226/fixtures/)与[实测文件大小和 SHA-256](evidence/cold-20261226/after/inputs.json)对应同一组输入。每档用一个入口世界、八份实际材质和内建立方体。两档首个固定步的状态哈希、画面哈希、主通道和四级阴影的提交量均与本页离屏结果一致。

- [改前复制回归](evidence/cold-20261226/red.log)测到五个标记组件被复制五次。整世界恢复改为直接写入待提交的列，所有字段、ID 和项目挂载校验成功后才调用旧世界的卸载钩子。200k 发布包的世界恢复与宿主准备中位数从 595.73 降到 123.39 ms。
- [改前验包回归](evidence/cold-20261226/verify-red.log)在校验后替换入口文件，旧流程第二次打开时已拿不到通过校验的字节。启动现在直接消费整包核验时读到的原文。其他文件的校验不跳过，切关必须重新读盘和校验。200k 发布包的读取与解码从 533.64 降到 411.14 ms。
- 200k 原生 JSON 为 705,568,532 B，读取与解码中位数 1,586.66 ms。200k 发布包 XGCB 为 97,401,367 B，释放中间文档仍需 129.24 ms，首次渲染提交另需 205.76 ms。该基线用于下文逐行解码对照。

### 缩进对照

另用临时副本对照，保留清单、材质和所有 JSON 值的字面量，逐行仅去掉前导空格及换行。两档均按原文、去缩进、去缩进、原文的顺序测量，每次独立进程。[首次对照进程的输出](evidence/cold-20261226/control-native-0.log)止于测试入口，进程退出码 `0xc0000005`，原因未确定。[重新采集的八次结果](evidence/cold-20261226/indentation.json)全部通过画面和状态核对，不计入正式五轮。

200k 文件从 705,568,532 B 缩至 209,964,074 B，读取与解码用时从 1,604–1,658 ms 降至 1,064–1,081 ms，读盘到首帧仍需 1,575–1,593 ms。50k 去缩进后读盘到首帧为 407–416 ms。当时两档均超预算。这组数据只适用于仍构造完整文档的读取方式。

### 逐行解码与实体分行保存

原生项目和发布包的启动入口现在直接把实体写入暂存列。原文仍一次读入内存，组件和字段缓冲按行复用。只有编辑、显式索取文档和切关等需要完整实体表的场合才保留整个 `WorldData`。两种入口共用旧世界的提交规则，最后一行、文件尾、版本和挂载全部有效才能发布。[异常回归](../../crates/xgc-store/tests/world_rows.rs)覆盖字段与组件数变化、转义 ID、错误版本、截断、尾部垃圾、重复 ID 与字段以及忽略单行错误。

[分配回归](../../crates/xgc-player/tests/player.rs)使用仅含数值变换的实体，从 64 增至 4,096 个。统计当前线程的 Rust 分配调用增量，包含启动宿主和计算状态哈希。[改前](evidence/rows-20261226/red.log)原生项目增加 24,211 次，发布包增加 20,172 次。[逐行读取后](evidence/rows-20261226/green.log)分别为 25 和 12 次。该计数不代表峰值内存或其他线程的分配。

同一份[原始输入](evidence/rows-20261226/original/inputs.json)先只改读取，再比较排版。逐行读取后，50k 原生项目仍需 391.17–418.44 ms。[去缩进对照](evidence/rows-20261226/compact/)保持所有数值字面量、状态和画面哈希，五轮为 264.50–274.28 ms。由此将原生世界保存改为每个实体一行，保留包络和世界字段的分行。[`WorldFormatter`](../../crates/xgc-store/src/world_rows.rs)只控制结构间空白。[旧排版回归](evidence/rows-20261226/format-red.log)与[新排版往返](evidence/rows-20261226/format-green.log)检验字符串、实体边界和再次编码的字节稳定性。世界 JSON v7 和 XGCB v8 的字段与类型均未变。

计时边界仍从探测路径到等待第一帧 GPU 队列完成。`read_decode` 现包含清单解析、原文读取和发布包核验，世界解码与建列合并进入 `restore_host`，`drop_document` 测原文和加载会话的释放。跨版本比较使用加载就绪和读盘到首帧两个总时间。

首次对照采集中，200k 原生文件在第 29,371,186 行报告多余字符，[中断样本](evidence/rows-20261226/interrupted/)没有计入五轮。核对文件摘要后按原顺序重跑整组，20 个播放器进程全部通过内容检查。采集脚本打印完整统计后以 `0xc0000005` 退出，单独对原始记录复核时按预算返回 1。两次异常的原因均未确定。正式验收独立重新生成输入，保留全部 20 个样本。

### 复核磁盘加载

在 `xgc/` 下用 Python 3.11 或更新版运行。第一条命令只读取仓库中的五轮实测。其余命令从头生成两个原生项目并用 `xgc pack` 发布，随后每轮启动四个独立进程，奇偶轮交替正序与倒序。需要空输出目录、约 1 GB 夹具空间以及可独占的硬件 GPU。

```powershell
python -X utf8 acceptance/cold.py acceptance/s1/evidence/parse-20261226/measure
$env:CARGO_INCREMENTAL = '0'
$env:RUST_TEST_THREADS = '1'
cargo build --release --locked --offline -p xgc-cli
$build = cargo test --release --locked --offline -p xgc-player --lib --no-run --message-format=json
$exe = ($build | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.target.name -eq 'xgc_player' -and $_.executable }).executable
python -X utf8 acceptance/cold.py ../tmp/s1-cold/fixtures --player-test $exe --prepare ./target/release/xgc.exe
python -X utf8 acceptance/cold.py ../tmp/s1-cold/results --player-test $exe --capture ../tmp/s1-cold/fixtures
```

[复核脚本](../cold.py)检查每轮测试退出、硬件、读取来源、世界和画面哈希、主通道和阴影提交实例数以及分段计时之和。任一轮读盘至首帧超过 300 ms 就返回非零。对 [改前两轮](evidence/cold-20261226/before/) 用 `--rounds 2`，对[只改世界恢复的中间结果](evidence/cold-20261226/inline/) 用 `--rounds 1`。

## 2026-12-26 真实窗口呈现

**50k 和 200k 均通过 60 Hz 专用窗口验收。** 磁盘加载结果见上文。实窗入口为 [static_city_window](../../crates/xgc-host/tests/static_city_window.rs)，与离屏测试共用[同一场景、材质、相机和画质](../../crates/xgc-render/tests/static_city/fixture.rs)，与 S5 共用[取帧、原生纹理合成和呈现](../../crates/xgc-host/tests/support/display.rs)。Windows 桌面以 1920×1080 客户区、Vulkan、`Bgra8Unorm`、FIFO 运行，显示器报告 60 Hz。只计到 `present()` 返回，不推断显示器扫描完成时间或输入延迟。

两个档位交替运行五对独立 Release 进程。每轮预热 100 帧，记录 240 帧。2,400 帧全部取帧并呈现，均在该固定步的下一个期限前返回。表中为各档五轮中最高的 p99，单位 ms。固定步起点、取帧、提交、返回和八个 GPU 通道的时间戳都可从[逐帧原始记录](evidence/window-20261226/)复算。

| 测量区间 | 50k | 200k |
|---|---:|---:|
| 渲染入口到提交 | 1.8011 | 1.6873 |
| 实际开始处理事件到 present 返回，含取帧 | 2.2724 | 1.9185 |
| 交换链取帧 | 0.0716 | 0.0692 |
| 合成命令提交 | 0.1256 | 0.0954 |
| present 调用 | 0.1216 | 0.0925 |
| GPU 八个通道合计 | 2.9066 | 5.5454 |
| GPU 首尾跨度 | 4.3176 | 6.8527 |
| 相邻 present 返回间隔，含定时等待 | 17.9594 | 17.7119 |

**计时边界。** [不限速提交的 200k 探针](evidence/window-20261226/probe.log)中，GPU 通道合计 p99 为 5.76 ms，首尾跨度 p99 却达到 50.08 ms。设备时间戳显示色调映射与窗口合成之间出现约 44 ms 的间隔。正式实窗测试沿用 S5 的绝对时间 60 Hz 调度，预热和计量接续，不跳步、不移动落后帧的期限。先取交换链图像再渲染场景。每帧包含四级阴影、主实例化、MSAA 解析、色调映射和窗口合成。预算同时检查 CPU 帧 6.7 ms、GPU 合计与跨度各 11 ms，以及四秒内全部 240 帧的呈现返回。上述结果只覆盖这一固定步口径。

**画面核验。** [改前两条回归](evidence/window-20261226/red.log)分别暴露了 S1 纹理缺少合成采样权限、交换链 BGRA 拒绝回读。现由同一个回读函数处理行对齐和红蓝通道顺序。预热前和计量后分别读取场景及合成后的交换链，回读等待不计入帧时间。两档场景哈希与下方离屏收据一致。窗口 RGB 与源纹理逐通道最大差均为 1，符合合成抖动的量化范围。50k 和 200k 的窗口哈希分别为 `1516e13a5e43c9d3` 和 `7983d7c0a09c1059`，各自五轮稳定。

### 复核窗口数据

在 `xgc/` 下执行第一条命令可直接重算每轮 p50、p95 和 p99。后续命令在 Windows 桌面重新采集，会短暂打开十次测试窗口。请使用未占用的输出目录。

```powershell
python -X utf8 acceptance/s1/window.py acceptance/s1/evidence/window-20261226
$env:CARGO_INCREMENTAL = '0'
$env:RUST_TEST_THREADS = '1'
$build = cargo test --release --locked --offline -p xgc-host --test static_city_window --no-run --message-format=json
$exe = ($build | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.target.name -eq 'static_city_window' -and $_.executable }).executable
python -X utf8 acceptance/s1/window.py tmp/s1-window --capture $exe
```

`S1_FRAME` 每行依次记录帧序号、起点、取帧耗时、渲染起止、合成提交耗时、呈现耗时、返回时间，以及按上文顺序排列的八对 GPU 起止时间戳。单位均为 ns。主机与设备各自使用独立的时钟原点。[复核脚本](window.py)逐行检查序号、计时边界、实窗配置、绘制数量、视口哈希和首末图像差，再核对每轮预算。

## 2026-12-26 静态实例剔除与提交顺序

**50k、200k 离屏计时和按进程采样的专用显存均在预算内。** 窗口结果见上文。场景保持 8 盏点光，其中 7 盏实际入槽，未改变灯槽上限。

### 对照结果

[原始样本、运行顺序与 RGBA8 对照](evidence/s1-visibility-20261226.json)以 `59a213c` 为改前版本。200k 在同一台 RTX 2060 上交替运行五对独立 Release 进程，顺序 AB、BA、AB、BA、AB。每进程预热 100 帧，采集 20 帧 GPU 时间戳。表中先取各进程 p99，再汇总五轮，保留全部样本。

| 200k GPU（ms） | 改前 p99 中位数 | 改后 p99 中位数 | 改后各轮 p99 范围 |
|---|---:|---:|---:|
| 主实例化 | 16.171008 | 3.391584 | 3.252416–3.601152 |
| 七个 pass 耗时之和 | 21.663904 | 7.635808 | 7.480896–7.935424 |
| 第一个 pass 开始到最后一个结束 | 22.889056 | 8.894880 | 8.538112–9.087488 |

50k 使用预热 3 帧、采样 5 帧的时间戳口径，改后总和与跨度 p99 分别为 2.529472 / 2.628320 ms。两档另用独立进程关闭时间戳，预热 3 帧、采样 7 帧，50k / 200k 渲染入口到提交的 CPU p99 为 0.5223 / 1.3912 ms。200k 五轮首次渲染到队列完成耗时 211.78–452.81 ms，有一轮超过 300 ms。该区间从已组好的世界起算，未覆盖项目读取。

两档各自对照的 8,294,400 字节 RGBA8 均完全相同，世界哈希、画面哈希及关闭点光和方向阴影的像素差数也相同。四级 2048² 阴影各绘制一次，主通道仍绘制一次，随后完成 MSAA 解析和色调映射。200k 主通道实际提交 160,472 个实例，四级阴影合计 333,376 个，改前分别为 200,000 和 800,000。50k 的相应提交数为 50,000 和 137,502。

使用下方脚本[独立复跑全部 16 个进程](evidence/s1-replay-20261226.json)，200k 的五轮中总和 p99 最高 8.12 ms，跨度 p99 最高 9.37 ms。两档帧哈希和逐字节对照均复现。复跑单独存档，未混入上表。

### 回归与适用范围

[旧版失败记录](evidence/s1-visibility-red.log)中，窄视口外的全部实例仍提交了一次绘制。[GPU 回归](../../crates/xgc-render/tests/static_visibility.rs)覆盖窄宽视口切换、方向光变化、屏幕外投影物、等深度异色物体与全量绘制逐像素对照。50k 首次复验还发现一个级联完全判空后只剩三次阴影绘制。现在判空的级联保守提交完整投射体，保留四次真实绘制的原断言。

[可见列表](../../crates/xgc-render/src/visibility.rs)只为至少 2,048 项的单模型静态批次分组，每组最多 32 项。相机和每级阴影由各自矩阵筛选，每实例传递一个 32 位槽号。仅对透视相机主轴区间分离并留有深度误差余量的组调整顺序。相交、贴边与可能打平的区间保留实体原序。点光、带姿态或形变的网格、小批次与多模型列表取顺序索引。

### 独立复跑

[对照工具](compare.py)按实际样本重算每个通道、总和与跨度的 p99，核对每帧总和、世界与画面、提交数和预算。只读复核使用已有收据中的像素对照记录。生成新收据时工具会逐字节对照实际帧缓冲，任一轮不达标即失败。两份可执行文件均为 `static_city` 的 Release 测试产物，需分别在基线版本与待验版本编译，输出收据路径须未占用。

```powershell
python -X utf8 acceptance/s1/compare.py acceptance/s1/evidence/s1-visibility-20261226.json
python -X utf8 acceptance/s1/compare.py s1-run.json --capture $beforeExe $afterExe $beforeCommit
```

在 `xgc/` 下运行下方 12 月 21 日的两档 CPU 和 50k GPU 命令。200k GPU 使用以下参数。两版本分别编译并按上表顺序运行，逐次更换 `XGC_S1_RGBA8_OUT` 的保存路径。测试只在 GPU 空闲时串行运行。

```powershell
$env:CARGO_INCREMENTAL = '0'
$env:RUST_TEST_THREADS = '1'
$env:XGC_S1_INSTANCES = '200000'
$env:XGC_S1_WARMUP = '100'
$env:XGC_S1_SAMPLES = '20'
$env:XGC_S1_GPU_TIMESTAMPS = '1'
$env:XGC_S1_RGBA8_OUT = Join-Path $PWD 's1-frame.raw'
cargo test --locked --offline -j 3 --release -p xgc-render --test static_city static_city -- --ignored --nocapture --test-threads=1
```

[进程专用显存采样](evidence/s1-wddm-20261226.json)按测试 PID 汇总同一时刻 WDDM 的 `GPU Process Memory\Dedicated Usage`。每档独立运行三次，50k 最高 253,009,920 B，200k 三次均为 353,677,312 B。最长轮询间隔 31 ms，极短暂的峰值可能落在采样之间。该收据只记录进程专用内存采样峰值，未把整卡占用、进程工作集或共享内存计入。轮询时的帧耗时不参加上表统计。

Windows 上使用 PowerShell 7 运行[独立采样脚本](../measure-memory.ps1)，通过 Cargo 的构建结果定位可执行文件。缺少进程计数器或有效采样时脚本会报错。

```powershell
$build = cargo test --locked --offline --release -p xgc-render --test static_city --no-run --message-format=json
$exe = ($build | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.target.name -eq 'static_city' -and $_.executable }).executable
1..3 | ForEach-Object {
    ./acceptance/measure-memory.ps1 -Executable $exe -Instances 200000
    ./acceptance/measure-memory.ps1 -Executable $exe -Instances 50000
}
```

## 2026-12-21 复跑

在仓库根目录执行 50k CPU 收据

```powershell
Set-Location xgc
$env:CARGO_INCREMENTAL = '0'
$env:RUST_TEST_THREADS = '1'
$env:XGC_S1_INSTANCES = '50000'
$env:XGC_S1_WARMUP = '3'
$env:XGC_S1_SAMPLES = '7'
cargo test --locked --offline -j 2 --release -p xgc-render --test static_city static_city -- --ignored --nocapture --test-threads=1
```

GPU 时间戳通道使用五个采样

```powershell
$env:XGC_S1_SAMPLES = '5'
$env:XGC_S1_GPU_TIMESTAMPS = '1'
cargo test --locked --offline -j 2 --release -p xgc-render --test static_city static_city -- --ignored --nocapture --test-threads=1
```

`XGC_S1_GPU_TIMESTAMPS=1` 会在设备支持 `TIMESTAMP_QUERY` 时记录每个 pass。CPU 门槛使用不带时间戳的七次采样，GPU 门槛使用五次时间戳采样。两个命令都要求独占设备和串行测试。

200k 高档收据使用同一命令，将 `XGC_S1_INSTANCES` 改为 `200000`。本轮的原始日志在 `tmp/xgc-goal-1221/s1-static-final/`。

## 2026-12-21 结果

机读收据见 [`s1-final-20261221.json`](s1-final-20261221.json)。50k CPU `renderer_entry_through_submit` 的 p50 / p99 为 0.6771 / 0.7749 ms，GPU pass 总和 p99 为 5.958624 ms，首个 pass 开始到最后一个 pass 结束的 p99 为 6.698528 ms。200k CPU p50 / p99 为 1.3885 / 2.1009 ms，达到 6.7 ms 预算。200k GPU pass 总和 p99 为 14.450368 ms，首个 pass 开始到最后一个 pass 结束的 p99 为 14.549984 ms，超过 11 ms 预算。50k 实例画面哈希为 `14d291c3ed90bc3f`，200k 实例画面哈希为 `c405258dbb22d4e3`。

优化只对满足静态世界条件的缓存生效。没有速度、动画、骨骼、形变、父级运行时变化时，DrawList、场景包围盒、阴影投射体和实例分桶复用同一世界修订号。检测到这些运行时组件或世界修订变化时，缓存立即失效，动画、速度和层级世界仍走完整准备路径。DrawList 排序后一次计算 `has_pose` 与 `single_model`，静态绘制、阴影准备和 CPU/GPU 分流复用这两个结果。两项缓存失效回归位于 `xgc-render` 的 renderer 测试中。

这轮结果关闭 200k CPU 子项，但保留四项开放条件。200k GPU 预算未达，显存只有 `nvidia-smi` 设备总量采样，峰值为 1,134 MiB，不能当作进程独占显存。正式窗口 present 还没有用 S1 专用夹具复核，磁盘场景反序列化和完整项目加载也没有纳入收据。它们继续列为割接开放条件，不能由本收据代替。

## 证据绑定

收据绑定到 JSON 中列出的 50k 与 200k 日志。所有日志的 SHA-256 已写入 JSON。提交后若代码或夹具再次变化，必须重跑并更新收据，不能沿用旧哈希。

## 2026-12-22 阴影帧绑定缓存复测

`ShadowTarget` 现在为四级 CSM 和六个点光面常驻十个 64 B uniform buffer / bind group，逐帧只写矩阵。50k、RTX 2060、Vulkan、Release、1920×1080、MSAA 4×、预热 3 步、时间戳采样 5 次的复测画面哈希仍为 `14d291c3ed90bc3f`。GPU pass 总和 p99 为 **5.600320 ms**，首尾跨度 p99 为 **5.766784 ms**，CPU 提交 p99 为 **0.4416 ms**。完整输出及 SHA-256 保存在 [`evidence/s1-shadow-frame-cache-20261222.log`](evidence/s1-shadow-frame-cache-20261222.log)，哈希为 `514785AC2420E02825343C389615D3C0CB5E05955D62C814335FF2C58EFD3CA6`。

该改动保持 200k GPU 门槛未关闭。它消除了阴影帧绑定的重复资源创建，但主实例化 pass 仍是主要 GPU 成本，200k 的 11 ms 预算需要另行专项优化和正式复验。

同一提交又按正式 20 次时间戳采样复跑 200k。画面哈希仍为 `c405258dbb22d4e3`，主实例化 pass p99 为 **15.976032 ms**，全部 GPU pass 总和 p99 为 **22.392000 ms**，首尾跨度 p99 为 **22.632000 ms**。前 9 个样本明显高于后续稳定样本，说明本机设备时钟 / 队列热身仍影响正式 p99。该收据不能关闭预算，完整日志和 SHA-256 见 [`evidence/s1-shadow-frame-cache-20261222-formal-200k.log`](evidence/s1-shadow-frame-cache-20261222-formal-200k.log) 与 `E6F5D9A005BB4298C63095AF33DB2704642C905441E7049FC3663C0F9F573BDF`。

随后把预热提高到 20 步再取 20 个样本。画面哈希仍为 `c405258dbb22d4e3`，主实例化 pass p99 **13.603264 ms**，全部 GPU pass 总和 p99 **19.056384 ms**，首尾跨度 p99 **19.183104 ms**。前两次采样仍处于设备热身区间，去除热身后稳定段约 13 ms，仍超过 11 ms。该轮进程峰值工作集为 524,636,160 B，`nvidia-smi` 仍无法提供 Vulkan 进程独占显存，不能替代显存门槛。完整日志和 SHA-256 见 [`evidence/s1-shadow-frame-cache-20261222-formal-200k-warm20.log`](evidence/s1-shadow-frame-cache-20261222-formal-200k-warm20.log) 与 `30D0D6D5A111A9AA7783D5C0E498914DFFA2D56ACA95EA70FD0C4003A038CAAD`。

再把预热提高到 100 步做设备热身探针。前四个样本仍在 16.6 ms，后续稳定段约 13.0–13.4 ms，20 样本 p99 为 **16.613728 ms**，首尾跨度 p99 为 **16.744160 ms**。这说明超预算不是简单的首次管线编译延迟。日志 SHA-256 为 `1547648BF035ED03F49B121CA34F319218493D0FD60CBBDC99766CB1051910F1`，见 [`evidence/s1-shadow-frame-cache-20261222-probe-200k-warm100.log`](evidence/s1-shadow-frame-cache-20261222-probe-200k-warm100.log)。

## 2026-12-22 顶点法线专用管线复测

主实例化管线增加了编译期 `HAS_VERTEX_NORMALS` 专门化。提供顶点法线的网格使用没有屏幕导数回退的专用片元管线，没有法线的网格继续使用原管线。`GpuMesh` 在上传和形变更新时记录法线存在性，默认管线和缺失法线的导数语义未改动。

50k 夹具的画面哈希仍为 `14d291c3ed90bc3f`，主实例化 pass p50 为 **3.866624 ms**。200k 夹具两次独立 Release、RTX 2060、Vulkan、预热 100 步、采样 20 步均保持画面哈希 `c405258dbb22d4e3`，GPU pass 总和 p99 分别为 **20.867488 ms** 和 **20.380672 ms**，仍超过 11 ms。冷渲染到队列完成分别为 **217.9092 ms** 和 **212.7525 ms**，低于 300 ms，但不替代正式磁盘场景加载门槛。

该改动保持 S1 200k GPU 门槛开放。原始日志见 [`evidence/s1-specialized-normals-20261222.log`](evidence/s1-specialized-normals-20261222.log)（SHA-256 `587E6AC8E6C1EFD37B71A65DE46B04B3B81192F7CEB2367590C6FEDD0EC72693`）和 [`evidence/s1-specialized-normals-20261222-rerun.log`](evidence/s1-specialized-normals-20261222-rerun.log)（SHA-256 `3055E0F8B26C8262047669ED54A035FDDA68F456594B442E0E8F68E4FAD5EE52`）。
