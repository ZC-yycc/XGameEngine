# S6 Editor City 收据

## 2026-12-28 中档自动验收

[采集与复核脚本](../editor.py)调用[生产编辑器控件的五万实体工作流](../../crates/xgc-editor/src/app/editor_city_tests.rs)。同一份 Release 程序先跑五个计时进程，再跑五个由 [WDDM 采集器](../measure-memory.ps1)单独观测的进程。十次各自新建项目，核对 50,000 个实体、49,949 条父子关系、2,000 个绘制项及项目清单和场景的 SHA-256。场景采用原生 v7 格式，大小为 19,780,357 B，开始和完成撤销后的世界哈希均为 `ac57d14b6fbfaecc`。

在 `xgc/` 下执行。前两条可在没有显卡的机器复核[入库收据](evidence/editor-20261228/)。后两条用于在带显卡的 Windows 上采集和复查新批次，需要 Python 3.11 以上、PowerShell 7、离线 Cargo 依赖、WDDM 计数器和支持时间戳的硬件适配器。使用尚不存在的输出目录，计量期间独占 GPU。

```powershell
python -B -X utf8 acceptance/test_editor.py
python -B -X utf8 acceptance/editor.py
python -B -X utf8 acceptance/editor.py --capture ../tmp/s6-mid
python -B -X utf8 acceptance/editor.py ../tmp/s6-mid
```

### 验收口径

- 每个计时进程测五次写盘后的项目打开、32 帧空闲、各十次选择、Inspector 输入、撤销和重做。操作后核对选中实体、编辑值和撤销栈。UI 的布局与网格生成按同一帧相加。分配次数和请求字节另开计数帧，限 Rust 测试线程。
- [离屏视口](../../crates/xgc-editor/src/app/editor_city_tests/viewport.rs)每进程测 30 帧。主通道一次绘制，四级 2048² 方向光阴影各一次绘制，另有 MSAA 解析和色调映射。用七个通道各自的相对起点和时长复算设备首尾跨度与耗时之和，两项独立检查。每进程比较开启时间戳前后整图，十个进程再逐字节核对 1,440,000 B 的视口结果。
- 旧日志的整数微秒无法精确还原总时长。当前按纳秒原值重建每轮的 p50、p95、p99，毫秒显示值只作交叉检查。以五轮 p99 的中位数与[中档预算](../../../Docs/引擎框架设计.md#132-预算)比较。内存按每个采样进程的峰值工作集与进程专用显存采样峰值之和判定，任何一轮超过 1,000,000,000 B 都失败。轮询间的短峰值可能漏采。
- [回归测试](../test_editor.py)会修改收据并重新计算摘要，核对漏跑、进程混用、分位数不变但错帧、单像素变化以及超出 1 ns 或 1 B 的拒绝路径。托管 CI 执行离线复核。

### 本机结果

i7-10700、RTX 2060、Vulkan 610.88、Windows、Rust 1.98.1 MSVC Release。UI 1280×720，离屏视口 800×450，4× MSAA，覆盖 52,493 个像素。表中为五轮各自 p99 的中位数与范围，单位为毫秒。

| 项目 | 中位数 | 范围 | 预算上限 |
|---|---:|---:|---:|
| 空闲 UI | 0.4297 | 0.3270–0.4384 | 8 |
| 层级选择 | 0.3212 | 0.3143–0.3346 | 8 |
| Inspector 编辑 | 0.3148 | 0.3142–0.3287 | 8 |
| 撤销 | 0.4049 | 0.3414–0.5197 | 8 |
| 重做 | 0.3466 | 0.3341–0.3571 | 8 |
| 视口 CPU 提交 | 1.3169 | 1.1023–1.4592 | 8 |
| 写盘后打开项目 | 153.1837 | 147.9745–154.9517 | 500 |
| GPU 首尾跨度 | 1.3519 | 0.6780–1.3784 | 4 |
| GPU 七通道合计 | 0.2045 | 0.2040–0.2057 | 4 |

内存五轮合计峰值最高为 **444,055,552 B**。该轮工作集峰值 308,355,072 B，专用显存峰值 135,700,480 B。每轮有 26–33 次非零专用显存采样，最长轮询间隔 34 ms。

### 边界与历史

项目打开使用刚写盘后的文件缓存。UI 操作与视口提交分开计量，原生窗口的合成、交互与呈现见[实窗复测](#2026-12-28-原生根窗口与编辑操作)。[12 月 21 日汇总](s6-final-20261221.json)和[12 月 22 日项目打开日志](s6-project-open-release-20261222-rerun.log)记录的是此前的 75,489,520 B 场景，只作历史参考。

## 2026-12-28 原生根窗口与编辑操作

XGC 编辑器按[上屏与延迟约定](../../../Docs/引擎框架设计.md)请求 `AutoNoVsync`，最大在途帧数请求为 1。播放器不变。旧配置直接采用 eframe 的 `AutoVsync` 和未指定的在途帧数。[入口回归](../../crates/xgc-editor/src/app.rs)先读到 `AutoVsync` 失败，改动后通过。改前首个 30 帧进程的取图 p99 为 48.4763 ms，`present` 调用为 0.1682 ms。该进程只作定位，不计入配对。

### 同机五对

使用上文同一 v7 项目、同一机器与 Rust 1.98.1 MSVC Release。A、B 的 706 个工作区源文件和清单只有 `app.rs` 不同，均已抽出同一个 `native_options()` 入口。顺序为 AB / BA / AB / BA / AB。每进程预热 12 帧，稳定采集 30 帧。五轮各算 p99 后取中位数，单位为毫秒，括号内是五轮的范围。每项直接用逐帧值计算。

| 项目 | A 默认配置 | B 编辑器配置 |
|---|---:|---:|
| UI 更新含视口提交，加同帧网格生成 | 8.0837（3.9524–10.8247） | 2.0675（1.9097–2.2049） |
| Painter 合计 | 49.3849 | 0.6333 |
| 获取交换链图像 | 48.4843（46.3509–49.0298） | 0.0194（0.0173–0.0342） |
| 队列提交 | 0.4460 | 0.0661 |
| `present` 调用 | 0.2570（0.2065–0.4649） | 0.5117（0.3898–0.6322） |
| 相邻返回间隔，每进程 29 个 | 51.1518 | 2.7242 |
| GPU 根窗口合成 | 0.042592 | 0.038912 |
| GPU 视口跨度加合成 | 1.713728 | 1.411840 |
| GPU 从视口到合成结束，含两次提交间隔 | 50.117600 | 1.796096 |

单独看 `present` 调用耗时有所增加。取图等待下降后，相邻返回间隔和含提交间隔的 GPU 总跨度均缩短。B 的 UI 五轮均在 8 ms 内，两种 GPU 计时五轮均在 4 ms 内。原生窗口仅测了此设备与驱动。由同一表面的能力列表按锁版 wgpu-core 的选择次序推得 A 为 `FifoRelaxed`、B 为 `Immediate`，其他设备可能回退。关闭垂直同步可能出现撕裂。查询覆盖同一设备队列上的七个生产视口 pass 和根窗口 `egui_render`。最后一帧返回后才读回时间戳。CPU 返回和 GPU 合成均不能证明桌面合成器的实际显示时刻。

### 控件操作

[实窗操作程序](native/actions.rs)在同一原生窗口单独测量，关闭时间戳查询。每进程先验证 30 帧稳态和回执，再做十轮操作，交替选择实体 1 和 2。按生产图元文字中心定位，等指针稳定 60 ms，仅向本进程根窗口发送 Win32 消息。系统补发桌面坐标时只重新悬停。按下和松开各一次，均须命中预定位置。输入走 End 与 X 的键盘消息，文本由窗口系统生成。测试程序不移动系统光标。按下与松开的坐标都从 winit 送到 egui 的事件核验。前置的选中实体 2、改名、撤销、重做、撤销由状态 API 准备，均不算入操作样本。

计时帧取点击或收到字符的那次生产更新和网格生成。下一帧先收齐相同 HWND 的呈现回执，再核对名字、选中实体、撤销栈、重做栈和世界哈希。输入与重做的值必须相同，撤销与最终恢复必须回到 `ac57d14b6fbfaecc`。悬停等待和核对用时均在操作帧之外。每次启动前后核验程序和项目摘要。

五轮共 300 个操作帧，均取得对应的 `present` 返回回执。下表为每进程十次同类操作的 UI p99，单位为毫秒。

| 操作 | 五轮中位数 | 范围 |
|---|---:|---:|
| 选择 | 1.7034 | 1.5079–1.9336 |
| 名称框聚焦 | 2.0381 | 1.7655–2.1255 |
| 名称输入 | 1.8114 | 1.7405–1.9178 |
| 撤销 | 1.6141 | 1.5111–2.1295 |
| 重做 | 1.6271 | 1.5319–2.1017 |
| 恢复原名 | 1.8902 | 1.7399–2.0586 |

试跑曾在输入超时、失焦或未改名、选中项未切换、恢复点到上一个按钮、窗口不在前台和悬停位置偏离时停止。另一次完成 60 步后把关窗释放设备的回调计为失败。修正后直接投递的[对照进程](evidence/window-20261228/control.log)完成了 60 步。随后[首轮失败](evidence/window-20261228/after-release.log)在第 29 步按下和松开均为 (367, 11)，同一帧末指针已在 (770, 327)，该组终止。加入松开后移动分帧的正式组使用五个新进程，收齐操作后先等设备完成，此时发生任何设备回调都拒绝。窗口销毁后再检查回调原因，驱动异常和回调被替换均拒绝。五个进程的关窗回调均为 `Dropped`，`after_release_moves` 均为 0。正式组没有事件被顺延。[离线复核](../window.py)拒绝任何发生顺延的样本。上述输入由 Win32 消息驱动，真实鼠标拖动和三档控件截图另见 [Gizmo 验收](../m3-mouse/README.md)。

### 独立项目复跑

旧入口从头生成项目和隔离程序，保留[整组输出](evidence/window-20261228/independent.zip)。稳态帧通过。首次操作进程完成 60 步，松开后有 2 条移动顺延，采集无效。随后独立五轮的前四轮通过，第五轮完成 60 步但有 1 条移动顺延，同样无效。另把窗口放在没有桌面指针的第二块显示器上，首次悬停位置为空，进程中止。以上均未混入前面的五轮正式数据。

两份顺延样本的编辑结果、最终世界哈希与关窗回调都正确。顺延会改变帧的输入范围，因此[回归测试](../test_window.py)要求逐份拒绝并报出条数。

### 根窗口重绘前发送点击

2026-12-28 在 `7ee3d71` 上用失败记录中的坐标回放按下、松开和移动。旧入口在 egui 收到当前帧之前拆走了第三个事件，下一帧再插回队首。仅凭顺延为零的汇总也无法还原点击的投递时机。

[隔离采集器](native/surface_probe.rs)现在等 winit 0.30.13 取到本进程根窗口的 `WM_PAINT`，在正常分派前用 [SendMessageW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendmessagew) 同步发送悬停或点击。只匹配本线程待处理的根窗口，发送前清空待办并复核进程身份。钩子返回 `false`，不吞消息、不主动发送重绘。生产编辑器、控件和重绘调度均未改动。原始输入改为只读，同一帧必须恰有一对位置正确的按下和松开。复现额外移动会立即拒绝，三个输入事件均留在原帧。

使用独立复跑的封存项目和同一份 Release 隔离程序，连续五个进程共完成 300 步。每进程 50 个 `paint_click` 回执，逐条与操作序号、根窗口句柄、坐标和随后完成呈现的编辑结果对应。50 步键盘输入均未产生点击。五轮松开后同帧追加移动均为零，关窗回调均为 `Dropped`。各类 UI p99 的五轮中位数如下，单位为毫秒。

| 选择 | 聚焦 | 输入 | 撤销 | 重做 | 恢复原名 |
|---:|---:|---:|---:|---:|---:|
| 1.9493 | 2.0468 | 1.8085 | 1.8002 | 1.7335 | 1.9430 |

[五轮原始记录](evidence/window-20261228/paint.zip)保留进程号、程序及项目摘要和日志。采集时分别启动第一轮和其余四轮，未补跑。下方批量命令将同一流程串行执行。首次异常即停，保留新目录，不能补入其他轮次。本次验证限同机根窗口输入与呈现返回，未复测第二块显示器，也未测桌面实际显示时刻。[验收机内存诊断失败](../s5/README.md#2026-12-28-验收机与程序校验)，上述短时结果不用于替代健康机器上的 M5 整批验收。

### 桌面首像素输出

在同一台 RTX 2060（驱动 610.88）上另起五个进程，以原生根窗口 1280×720、生产视口 800×450、`AutoNoVsync → Immediate`、最大在途帧请求 1 复测。每轮预热 12 帧，再记 30 帧。[五轮原件](evidence/window-20261228/display.zip)包含程序与项目摘要、进程号、CPU / GPU 帧、呈现编号和驱动时间戳。仅测编辑态稳态窗口，未注入输入。这台机器仍有[内存诊断失败记录](../s5/README.md#2026-12-28-验收机与程序校验)，此处只复核计时路径和同机现象。

[隔离构建](native/patch_display.py)只在指定 `--display` 时改写锁版 wgpu-hal 23.0.1 的副本。[测量模块](native/display.rs)在原始根窗口提交上附加 [VkPresentId2KHR](https://docs.vulkan.org/refpages/latest/refpages/source/VkPresentId2KHR.html)，编号为采样帧下标加一。只请求队列操作结束和首像素输出，目标时间为零。最后一个样本返回后才按顺序读取完整回报。按 [Vulkan 呈现阶段定义](https://docs.vulkan.org/refpages/latest/refpages/source/VkPresentStageFlagBitsEXT.html)，`FIRST_PIXEL_OUT` 是呈现引擎向显示硬件送出首像素的时刻。该表面不支持 `FIRST_PIXEL_VISIBLE`，无法推断面板实际发光时间。[阶段时间为零](https://docs.vulkan.org/refpages/latest/refpages/source/VkPastPresentationTimingEXT.html)只记为不可用，不能证明被替换或丢帧。

两阶段各有独立的[本地时钟](https://docs.vulkan.org/refpages/latest/refpages/source/VkTimeDomainKHR.html)。仅对首像素输出做[主机校时](https://docs.vulkan.org/refpages/latest/refpages/source/vkGetCalibratedTimestampsKHR.html)。[首次第五轮](evidence/window-20261228/sync-offset.log)的起止偏移点估计分别为 100 和 300 ns，超过原算法容差，整批终止。主机 QPC 每格 100 ns，校时调用本身横跨 6 格和 14 格。现以调用前后的 QPC 包住校时读数，加驱动最大偏差和两个主机读数的量化误差。前后偏移范围必须相交。估计耗时时按覆盖两次范围的外沿计算上下界，假定短采样期间偏移未越出此范围。[离线检查](../window.py)还要求全部 Vulkan 调用和 CPU 返回时刻能对齐到同一组 Painter 执行区间。缺回报、错序、异窗、时钟变更、只有 CPU 和 GPU 帧均拒绝。

以下是重新连续采集的五轮，未补入首批数据。单位为毫秒。耗时从进入 `vkQueuePresentKHR` 算起。有效输出每轮只有 4–5 个，表中列最大值，此时与最近秩 p99 相同。间隔直接用相邻有效首像素时刻相减。

| 轮次 | 有时刻 / 提交 | 最长输出间隔 | 最长提交到输出估计范围 | 下界超过两倍最长间隔 |
|---:|---:|---:|---:|---:|
| 1 | 5 / 30 | 16.6880 | 30.150197–30.151403 | 0 |
| 2 | 5 / 30 | 16.6998 | 28.995297–28.996703 | 0 |
| 3 | 5 / 30 | 16.6709 | 29.241096–29.242504 | 0 |
| 4 | 4 / 30 | 16.7555 | 26.554997–26.556403 | 0 |
| 5 | 5 / 30 | 16.7472 | 48.411297–48.412903 | 5 |

150 次提交回报全部完整，126 次首像素时间不可用。第五轮除末帧之外的四次有效输出也都超过两个实测间隔。[上屏目标](../../../Docs/引擎框架设计.md)仍待复验。最长输出间隔可能跨过多个刷新周期，因此只标记明显超出的样本。其他轮次不能据此判定达标。现有数据无法定位延迟发生在驱动还是桌面合成器，也不能外推为点击到像素的耗时。

### 队列完成后的等待

**主要等待发生在呈现队列操作完成之后。** 12 月 28 日继续用同一 50,000 实体项目和原生窗口配置。两批各五轮，每进程重新预热 12 帧并采 30 帧。实际交换链图像数为 2，按[交换链计时属性](https://docs.vulkan.org/refpages/latest/refpages/source/VkSwapchainTimingPropertiesEXT.html)核实每轮首尾均为固定刷新，周期 16,666,666 ns。以下为毫秒，取该批全部样本的极值。后两列只对首像素时刻非零的帧计算。

| 原件 | 有时刻 / 提交 | 提交到队列完成最大上界 | 合成结束到队列完成最大上界 | 队列完成到输出最小下界 | 提交到输出最大上界 |
|---|---:|---:|---:|---:|---:|
| [第一批](evidence/window-20261228/stages.zip) | 24 / 150 | 5.393061 | 5.395482 | 15.238640 | 29.571763 |
| [独立复测](evidence/window-20261228/repeat.zip) | 21 / 150 | 4.155422 | 4.038443 | 15.421848 | 30.399960 |

两批 45 个有效输出逐帧比较，全都满足**队列完成后等待的下界大于该帧提交至队列完成的上界**。其余 255 次首像素时间不可用。两批均未复现此前第五轮 48.41 ms 峰值。复算此前第五轮的第 27、29 帧，两次提交相隔 3.666700 ms，队列完成相隔 4.970976 ms，首像素输出相隔 16.666600 ms。末帧比前一次有效输出多等约 13 ms，其中队列完成间隔和输出间隔相差约 11.70 ms。每个间隔只在本阶段内相减，旧样本不能给出单帧的队列后绝对耗时。首像素完成前的等待还可能涉及窗口合成、驱动和刷新调度，目前无法再分。采集未改生产呈现策略，超限项继续开放。

[首次分段试跑](evidence/window-20261228/stage-drift.log)只在采样两端校时，约 88 ms 内 GPU 和队列时钟相对主机分别漂移约 6 µs，固定偏移区间不相交。该次未计入两批。[采集器](native/display.rs)改为同时读取 QPC、设备、队列操作结束、首像素输出四个时钟。[设备 tick](https://docs.vulkan.org/refpages/latest/refpages/source/VkTimeDomainKHR.html)比对 GPU 合成 pass 末戳，两个[呈现阶段](https://docs.vulkan.org/refpages/latest/refpages/source/VkSwapchainCalibratedTimestampInfoEXT.html)分别绑定同一条交换链。保留最后一帧预热、每次提交前后、读回前后共 63 个校时点。使用预分配缓冲，在样本外输出逐帧校时记录。校时本身会增加 CPU 工作，不能用来替代前文无插桩性能对照。

[复算](../window.py)先检查有序性、各点与对应提交的关系和最短校时间隔能否分辨漂移。对 GPU 合成和队列结束，分别在各自时钟中找相邻校时点，以两端 QPC 调用范围、驱动偏差和主机量化误差限定完成时刻。首像素继续核验偏移范围，逐点复核并取覆盖所有读数的外沿。每帧先计算上下界，再汇总。新样本按两个固定刷新周期统计超限。历史样本仍只按最长实测间隔点名。

第一批采完后，归档清单按文件名字母排序时将 `receipt.json` 放在 `stages-1.log` 前面，旧检查误报缺文件。修正两边排序后直接复核原包和五份原始日志，未改包或补轮。[回归测试](../test_window.py)锁定两个包的摘要，并拒绝用同一批进程充当复测。机器健康限制同上。

### 呈现模式对照与末帧

**保留生产配置 `AutoNoVsync`。** 12 月 28 日，同一台 RTX 2060 上，Mailbox 在[首批](evidence/window-20261228/modes.zip)五对中的请求到首像素延迟上界均较低，[独立复测](evidence/window-20261228/modes-repeat.zip)仅两对较低。只看前 29 帧，两批的中位数也分别向相反方向变化。复测中 Mailbox 有一轮取图耗时达到 1.039 ms。没有稳定的收益支持切换。

两批沿用上节工况和校时，每批五对独立进程，顺序为 AB、BA、AB、BA、AB。单次 Mailbox 启动试跑仅验证采集可用，未参与配对。A 使用生产选项，B 只在隔离程序中改为 Mailbox。从成功创建并用于提交的交换链核对 [Vulkan 呈现模式](https://docs.vulkan.org/refpages/latest/refpages/source/VkPresentModeKHR.html)，A 为 Immediate（0），B 为 Mailbox（1）。在途帧请求均为 1，底层最少请求 2 张图像，实际均为 2 张，固定刷新周期 16,666,666 ns。离线复核同时检查程序摘要、设备、进程、视口和两批原始 QPC 时间顺序。

耗时单位为毫秒，先按进程取 p99，再取五轮中位数。返回间隔取相邻两次 `present` 返回的时间差。最后两列从同次呈现请求算到首像素，只统计有时刻的回报。每轮样本少于 100 个，按本仓库的取整方式，单轮 p99 即该轮最大值。

| 批次与模式 | 有效回报 | UI | GPU | 取图 | 返回间隔 | 全部帧上界 | 前 29 帧上界 |
|---|---:|---:|---:|---:|---:|---:|---:|
| 首批 Immediate | 23/150 | 2.086 | 1.491 | 0.022 | 4.665 | 24.872 | 18.793 |
| 首批 Mailbox | 20/150 | 1.836 | 1.406 | 0.020 | 4.975 | 22.716 | 18.626 |
| 复测 Immediate | 22/150 | 1.935 | 1.481 | 0.020 | 4.872 | 26.826 | 18.800 |
| 复测 Mailbox | 23/150 | 1.919 | 1.659 | 0.059 | 4.845 | 28.448 | 18.963 |

第 30 帧之后，[采集器](native/display.rs)先轮询显示回报，再提交下一帧。20 轮中每轮末帧的延迟下界都超过此前所有有效回报的上界（`final_peak`）。主统计保留全部帧，额外给出前 29 帧的上界（`nonfinal_output_upper`）。末帧缺测单列为 `final_unavailable`，不能拿上一个回报替代。历史 [display.zip](evidence/window-20261228/display.zip) 第五轮前 29 帧的上界仍达到 36.247 ms，且有四个有效样本的下界超限，单凭末帧无法解释。

这两批 88 次有效输出的最大上界为 32.972 ms，512 次缺测。没有复现历史超限，也无法据此判定延迟已消除。此项不包含输入到显示的全程测量。

### 连续提交与超限复现

**超过两个刷新周期的延迟已复现，7 次发生在末帧之前。** 12 月 28 日以同一隔离程序按 AB、BA、AB、BA、AB 执行[五对实窗](evidence/window-20261228/continuity.zip)。两组均预热 12 帧，生产选项、工况、实际交换链模式（Immediate）、图像数（2）与固定刷新周期（16,666,666 ns）相同。A 在 30 帧后统一读回，B 连续提交 60 帧再读回。B 只在离线复核时分成两段，60 帧共用同一条 CPU、GPU 与交换链时间线，共 123 个校时点。

| 组别 | 提交 | 有效回报 | 缺测 | 超过两周期 | 其中非末帧 | 请求到首像素最大上界 |
|---|---:|---:|---:|---:|---:|---:|
| A（30 帧） | 150 | 29 | 121 | 8 | 7 | 55.978 ms |
| B（60 帧） | 300 | 43 | 257 | 1 | 0 | 33.453 ms |

B 前后半段分别收到 22 和 21 个有效时刻。五轮第 30 到 31 帧的返回间隔为 1.827–2.857 ms，第 30 帧的首像素时刻全部缺测，不能直接比较同一帧在两种读回时机下的上屏延迟。两组各有三轮可确认峰值在末帧。此次 B 组不能证明连续提交能消除排队。

先用每帧请求到首像素的耗时下界与 33,333,332 ns 严格比较，再按同一帧校时范围区分队列完成后的等待。以下编号是组别、轮次和从 1 起算的 `present_id`。[复核程序](../window.py)中 `long_outputs` 以有效回报数为分母，下列分项均以已确定超限的帧数为分母。

| 队列完成到首像素 | 判定 | 对应提交 |
|---|---|---|
| 单段确定超限 | 下界超过两周期 | A1 #30、A3 #2、A3 #4 |
| 单段确定在线内 | 上界不超过两周期 | A3 #1、A3 #13、B1 #60 |
| 单段仍不确定 | 区间跨过判定线 | A1 #2、A1 #10、A3 #6 |

9 次超限的队列后等待下界都大于请求到队列完成的耗时上界。最慢的是 A3 #4，全程 55.971–55.978 ms，队列完成后仍等了 37.373–39.831 ms。同帧 CPU `present` 用时 5.388 ms，距上次有效输出仅 16.674 ms。CPU 调用和相邻输出间隔都不能替代单帧延迟。现有时钟仍无法区分驱动与桌面合成器各自的等待。

首次编译隔离程序时，`rustc` 在 `wgpu-hal` 上以 `0xc0000374`（堆损坏）退出。核对源码、依赖和插桩摘要后，换新隔离目录以相同输入单任务重建成功，单次 60 帧试跑未计入五对。鉴于[本机内存诊断失败](../s5/README.md#2026-12-28-验收机与程序校验)，本次仅作定位。仍须在健康机器上关联同帧的呈现与桌面合成事件，验证改动后能否消除超限。

### 复跑

[原始帧](evidence/window-20261228/frames.zip)和[摘要](evidence/window-20261228/receipt.json)随提交保存。托管机从帧号、设备时钟和操作前后状态重算。以下命令在 `xgc/` 下运行。

```powershell
python -B -X utf8 acceptance/test_window.py
python -B -X utf8 acceptance/window.py
```

在 64 位 Windows 上使用 100% 缩放、Vulkan 和同款测试显卡。先用项目打开测试生成独立项目。构建需要已缓存的锁版依赖，指定未占用的实验名。请在测试窗口自动关闭前保持桌面空闲。

```powershell
$env:XGC_S6_OUTPUT_ROOT = Join-Path $PWD "../tmp/s6-window-city"
cargo test --release --locked --offline -p xgc-editor --lib -- app::editor_city_tests::editor_city_50k_project_open --exact --ignored --test-threads=1
$city = (Get-ChildItem $env:XGC_S6_OUTPUT_ROOT -Directory -Filter "project-*" | Sort-Object LastWriteTime -Descending | Select-Object -First 1).FullName
python -B -X utf8 acceptance/s6/native/prepare.py --city $city --prepare sample --build
$sample = "../tmp/xgc-s6-native/sample"
python -B -X utf8 acceptance/s6/native/capture.py $city "$sample/timing.log" "$sample/window.exe" timestamps
python -B -X utf8 acceptance/s6/native/capture.py $city "$sample/actions" "$sample/window.exe" actions --batch
```

显示计时单独构建。需设备和窗口支持 [VK_EXT_present_timing](https://docs.vulkan.org/refpages/latest/refpages/source/VK_EXT_present_timing.html)、呈现编号、固定刷新周期、设备时钟及两个呈现阶段本地时钟到 QPC 的校准。能力不足会中止。使用同一程序写到两个未占用的新目录，分别检查 `unavailable`、`long_outputs` 和 `long_after_queue`。离线校验通过只表示能重算原始记录。

```powershell
python -B -X utf8 acceptance/s6/native/prepare.py --display --city $city --prepare desktop --build
$desktop = "../tmp/xgc-s6-native/desktop"
python -B -X utf8 acceptance/s6/native/capture.py $city "$desktop/runs" "$desktop/window.exe" display --batch
python -B -X utf8 acceptance/s6/native/capture.py $city "$desktop/repeat" "$desktop/window.exe" display --batch
python -B -X utf8 acceptance/window.py --stage-pair "$desktop/runs/stages.zip" "$desktop/repeat/stages.zip"
```

呈现模式对照还要求同一窗口支持 Immediate 和 Mailbox。在同次开机内用上面的程序依次采集，目录须未占用。`--modes` 也可只传首批，默认复核会检查两份封存包。

```powershell
python -B -X utf8 acceptance/s6/native/capture.py $city "$desktop/pairs" "$desktop/window.exe" compare
python -B -X utf8 acceptance/s6/native/capture.py $city "$desktop/recheck" "$desktop/window.exe" compare
python -B -X utf8 acceptance/window.py --modes "$desktop/pairs/modes.zip" "$desktop/recheck/modes.zip"
```

连续提交对照用同一份 `--display` 程序，要求驱动支持保存 60 份计时回报。单进程试跑可使用 `continuous`，以下命令采集并复核五对。

```powershell
python -B -X utf8 acceptance/s6/native/capture.py $city "$desktop/sequence" "$desktop/window.exe" continuity
python -B -X utf8 acceptance/window.py --continuity "$desktop/sequence/continuity.zip"
```

[生成器](native/prepare.py)校验项目和依赖摘要，在独立目录接入[原生采集](native/native_s6.rs)、[根窗口](native/surface_probe.rs)和[交换链计时](native/patch_painter.py)。生产依赖、锁文件和命令行不增加采样入口。复跑当前配置时会对照封存机器的窗口尺寸、模式和时钟周期。正式组的操作采集另行编译，生产源码与 B 相同。
