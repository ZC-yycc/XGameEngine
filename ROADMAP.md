# XGC 阶段状态

> **体裁为状态台账。** 优先级见[差距分析](Docs/差距分析.md)，验收方法见[验收入口](xgc/acceptance/README.md)，使用说明见[根目录指南](README.md)。

## 整体路线图

**当前任务**　[Core](#核心优化-goal) · [Editor](#编辑器-ui-框架重构)　｜　**已有能力**　[游戏交付](#首款可交付游戏) · [编辑器面板](#编辑器面板)　｜　[验收状态](#验收状态)

### 2026-12-28 原生工作区

- [x] [XGC 一键构建、源码项目准备与 Windows 交付](README.md)
- [x] [XGame 四个原生场景与两个原生行为](xgc/examples/behaviors-plugin/README.md)
- [x] [移除旧工作区、转换工具、过期插件入口及构建时的历史检出依赖](Docs/决策记录.md#产品切换)
- [x] [原生项目与整包回放](xgc/acceptance/m6-samples/README.md)
- [x] [两个签名包的隔离发布、增量更新、进程中断与回滚](xgc/acceptance/m6-real/README.md)

### 首款可交付游戏

- [x] [场景首帧、父子变换、拾取与手柄一致性](xgc/crates/xgc-editor/src/app/first_frame_tests.rs)
- [x] [按模型和子树范围聚焦](xgc/acceptance/m3-mouse/README.md#模型和子树聚焦)
- [x] [场景保存点、切场和退出变更摘要、冲突另存与首次保存窗口](xgc/docs/modules/编辑器.md#保存与离开场景)
- [x] [工程来源、另存清单、可用空间与副本复核](xgc/docs/modules/编辑器.md#独立工程回归)
- [x] [Project Manager 停靠、目录选择、创建预检与导入](xgc/docs/user-guide.md#从空文件夹创建工程)
- [x] [最近工程检索、固定、来源与重定位](xgc/docs/user-guide.md#打开与重新定位工程)
- [x] [模板相机预览、试玩快捷键、收集关路线编辑和跨进程试玩](xgc/acceptance/m3-mouse/README.md#从空目录制作收集关)
- [x] [新工程键位登记、Play 验证工程键位与组包校验](xgc/acceptance/m3-mouse/README.md#从空目录到两个场景)
- [x] [场景登记、显式入口、入包状态与构建顺序拖动](xgc/acceptance/m3-mouse/README.md#从空目录到两个场景)
- [x] [材质选择、拖放、预览与引用定位](xgc/acceptance/m3-mouse/README.md#材质绑定与引用定位)
- [x] [模型选择、几何预览、引用定位与换模后拾取](xgc/acceptance/m3-mouse/README.md#模型绑定与几何复验)
- [x] [Lua 脚本挂载、排序、源码预览与逐项反查](xgc/acceptance/m3-mouse/README.md#脚本挂载与切场)
- [x] [音频绑定、试听和引用追踪](xgc/acceptance/m3-mouse/README.md#音频绑定与独立试听)
- [x] [Play 错误定位、修复与热重载](xgc/acceptance/m3-mouse/README.md#play-诊断与热重载)
- [x] [游戏身份、正式与预览槽位隔离、只读安装续玩](xgc/acceptance/README.md#存档与续玩)
- [x] [写盘失败保留旧档、暂停游戏与跨场景重试](xgc/acceptance/dawnline/README.md#保存失败与重试)
- [x] [未写入进度的关窗确认、取消和保存后退出](xgc/acceptance/dawnline/README.md#存档失败时关窗)
- [x] [语言、音量、键位和画质按用户保存，回放与预览分区](xgc/acceptance/README.md#玩家设置)
- [x] [六语、字形与界面操作](xgc/acceptance/README.md#六语界面)
- [x] [内嵌六语回退字库与系统字体依赖提示](xgc/docs/user-guide.md#六语界面)
- [x] [原生玩家窗口、交换链呈现与游戏内设置](xgc/acceptance/dawnline/README.md#原生窗口)
- [x] [游戏 UI 合批、按需重绘与菜单内存复验](xgc/acceptance/dawnline/README.md#设置菜单内存复验)
- [x] [运行时基础内存、图形设备选择与首屏基准](xgc/acceptance/dawnline/README.md#运行时基础内存与首屏)
- [x] [Windows 双文件独立导出、启动复验与旧版保护](xgc/acceptance/README.md#独立游戏导出)
- [x] [从空目录制作破晓航线、实窗续玩通关与独立导出](xgc/acceptance/dawnline/README.md)
- [x] [破晓航线 ZIP 解压回放与启动前逐文件核对](xgc/acceptance/dawnline/README.md#核对交接包)
- [ ] [其他开发者独立制作与干净 Windows 双账户交接](xgc/acceptance/dawnline/README.md#目标机交接)

### 核心优化 Goal

最终目标是让项目作者独立交付[高端写实开放世界](xgc/acceptance/开放世界.md)。按[核心优先级](Docs/差距分析.md#写实开放世界)推进，以下阶段均需独立证据。

- 🟨 A [S0 作者表面函数](xgc/acceptance/开放世界.md#作者-shader-与扩展接口)。Core `592f22a` 可在 Rust 宿主加载可信 WGSL，刚体与蒙皮共用，失败保留原管线。扩到 16,128 个动态物体与四级实时阴影，[内置和恒等扩展各 20 对](Docs/决策记录.md#作者表面函数与扩容实窗)，均未观测到超过 2% 的稳态回退，仍有超时轮次。
- 🟨 B 近景街段。[S1 项目材质](xgc/docs/modules/渲染管线.md#项目材质)已接入 GUID 绑定、单个强度参数、三种贴图用途、显式重载和随包分发。[原生场景、目录包、单文件包](Docs/决策记录.md#项目材质与单文件包)像素一致。Core `93c0256` 支持[各文件定义同名辅助函数](Docs/决策记录.md#项目材质的同名辅助函数)。两份海岸材质独立编写 `shade`，三种来源的图像均与原始海岸版一致。待通用类型反射、变体缓存、真实街段和独立设备交付。
- 🟨 C 跨区山路。已有[百公里坐标与时间稳定性](Docs/决策记录.md#百公里处的跨区固定步与时间稳定性)、[按预算装卸原生分区](Docs/决策记录.md#整列接管分区)和[分区进度与跨进程回访](Docs/决策记录.md#分区进度与跨进程回访)。五轮 9.984 km、60 Hz 模拟共 49,925 步无超期，390 次换区提前就绪，提交 P99 为 0.9888 至 1.1145 ms，3 轮达到 1 ms 预算。另有[后台存档与实窗复测](Docs/决策记录.md#保存回执与实窗模拟)。机械盘每 30 步保存时，画面推进 P99 的五轮中位数由 136.68 降到 20.65 ms，每 3 步保存仍有 250.31 ms。Core `4a67491` 和 `47af6a8` 接入[场景分区目录、随包依赖与读档首帧](Docs/决策记录.md#场景驱动的分区与读档首帧)。三种来源在四分区回放中像素一致，另有 256 单元的五轮[读取与提交对照](xgc/bench/README.md#工程和包内分区)。[石廊联验](Docs/决策记录.md#石廊跨区的表面程序)已跑外部模型、贴图和四级阴影，`aa81857` 让单文件包离屏新区装入帧从 21.440 降至 7.902 ms，五轮实窗推进 P99 中位数仍为 28.801 ms。随后[复用多模型分组与天空照明](Docs/决策记录.md#石廊的静态分组和天空照明)，独立包离屏整步 P99 从 4.567 降至 3.886 ms，五对实窗推进 P99 中位数从 28.747 降至 26.205 ms。最终版一轮达 41.502 ms，五轮均未过线。[固定步重绘截止](Docs/决策记录.md#石廊的固定步采样与重绘截止)修正后，延迟注入五轮的重复帧从 1,955 次降至 0，推进 P99 中位数从 57.529 降至 27.260 ms。正常档从 25.447 降至 25.301 ms，仍未过线。Core `65f1459` 消除[换区后的重复分组与上传](Docs/决策记录.md#换区后的重复分组与上传)，单文件包换区后一步的 CPU 绘制中位数从 2.015 降至 1.289 ms，实窗推进 P99 从 26.083 降至 24.911 ms。五轮均超过 16.67 ms。Core `04545dd` [提前解码邻区贴图](Docs/决策记录.md#邻区贴图的提前解码)，铜顶首用时独立包离屏 CPU 绘制从 7.083 降至 3.895 ms，240 张回放图一致。实窗推进 P99 中位数 25.153 ms，五轮均超线。Core `4c9f23c` [修正天空管线的目标格式](Docs/决策记录.md#天空管线与场景附件)，实窗推进 P99 中位数从 25.092 降至 22.457 ms，五对均下降，仍未过线。Core `b1e5487` [共用刚体分组](Docs/决策记录.md#混合刚体的阴影与主绘制)，石廊推进 P99 中位数 22.385 → 21.125 ms，五对均下降，仍超线。`4ae7f7c` [合并范围与实例打包](Docs/决策记录.md#刚体范围与实例流)后对比 `16e6051`，P99 中位数 22.025 → 20.898 ms，每对改善，五轮都未过线。下一步拆分换区时多次提交的线程与 GPU 等待。待验跨场景分区存档、按预算上传与回收、导航、地形植被及完整山路实窗。
- [ ] D 海岸山城。组合间接光、天气、反射、战斗和可扩展通道。
- [ ] E 全世界交付。独立作者、跨设备、原生和打包回放以及两小时长测。

- 🟨 独立物体的层级传播与静态绘制复用。Core 分支 `codex/xgc-core-performance` 从 `9db7072` 起步，交接提交 `15a20a4`，待合入。[五对实窗与层级实测](Docs/决策记录.md#独立物体的变换传播)中，十万独立静态单线程 P95 从 48.540 降至 1.827 ms。8 线程配置下 1,398,101 个独立静态实例的 P95 五轮均在 60 FPS 预算内。仅限[实窗网格负载](xgc/bench/README.md#独立物体的层级与实窗)，单批绑定上限仍为 128 MiB。
- [x] [十万独立动态物体与基色纹理](Docs/决策记录.md#十万独立动态物体与基色纹理)。同机 Vulkan 720p 实窗、8 线程、全量移动，五轮 P95 从 38.418 降至 9.401 ms，6,000 帧长测 P95 为 9.624 ms，超时 0 帧。五万动态、十万静态和深树复验通过。基色纹理按线性空间生成多级纹理，经过 GPU 远近像素与运动差验证。
- [x] [默认单线程 10 万与 8 线程 17.5 万动态物体](Docs/决策记录.md#平移实例流与实时阴影)。Core 实现 `c2885e5`，720p Vulkan 全可见实窗，两档五轮和各 6,000 帧长测通过。长测 P95 分别为 7.499 / 14.891 ms，超时 0 / 16 帧。另测 [880 个多模型多材质动态物体与四级实时阴影](xgc/bench/README.md#多模型运动与阴影)，阴影提交从 3,520 降到 12 次，512² 阴影相对高分辨率参考的 RGB 平均绝对误差降低 11.6%。
- [x] [逐轮 P99 与多模型阴影实窗](Docs/决策记录.md#动态物体慢帧与实窗级联阴影)。Core `3bda0d3` 在 8 线程 17.5 万独立动态实窗中，五轮 P99 为 13.243–14.575 ms，长测 14.066 ms，1/6000 帧超时。带分时监测的独立复测五轮和长测都通过，长测 P99 为 14.559 ms，19/6000 帧超时。另两组有同机争用，长测未通过。默认单线程 10 万长测 P99 为 7.167 ms。9,216 个运动体、3 种模型、8 种材质、四级实时阴影另做实窗，1024² 阴影空间与帧间误差分别下降 16.2% 和 11.3%。
- 🟨 [动态回归与 20 万探测](Docs/决策记录.md#作者表面函数与扩容实窗)。默认单线程 10 万及 8 线程 17.5 万五轮和长测均通过，长测 P99 分别为 6.676 / 15.008 ms。20 万短测通过 4/5 轮，长测 P99 为 16.769 ms，该次未通过。Core `65f1459` [复测三档](Docs/决策记录.md#换区后的重复分组与上传)，均通过五轮及 6,000 帧长测，长测 P99 分别为 5.379、8.941、9.874 ms。Core `4c9f23c` [长测 P99](Docs/决策记录.md#天空管线与场景附件) 分别为 5.217、8.936、9.595 ms，三档零超期。17.5 万短测 P99 五对均高于对照，需继续跟踪。`b1e5487` [三档复测](Docs/决策记录.md#混合刚体的阴影与主绘制) 5.786、9.059、10.198 ms，五轮和长测均通过，长测零超期。`4ae7f7c` [三档长测](Docs/决策记录.md#刚体范围与实例流) P99 为 5.806、8.734、9.727 ms，五轮及长测均通过，18,000 帧零超期。仅覆盖单批全可见平移实窗。
- [x] [实窗分段、切场与旋转阴影](Docs/决策记录.md#实例分段和级联混合带)。Core `87e38b9` 全可见平移，默认单线程 10 万、8 线程 17.5 万和 20 万的五轮及各 6,000 帧长测均通过，长测 P99 为 5.329 / 9.146 / 9.861 ms，均无超时。8 线程 30 万也过逐轮 P99，长测 P99 为 15.176 ms，超时 15 帧。修正阴影混合带并复测 25 帧相机前移和旋转。保留 8 线程切场后静态 P95 回退记录。
- [x] [全可见原序复用与四档实窗](Docs/决策记录.md#实例分段和级联混合带)。单线程 10 万和 8 线程 17.5 万、20 万、30 万各五轮与 6,000 帧长测通过。长测 P99 为 5.005、9.041、10.059、14.502 ms，只有 30 万有 2 帧超时。各组切回 10 万静态后，P50 比驻留版降约 13%，切场首帧仍超预算。
- 🟨 四级 1024² 实时阴影、3 模型、8 材质。16,128 个独立转动和平移的物体在驻留版 20 轮全部通过，2,000 帧零超时。扩到 20,736 个，索引版内置和作者雨湿表面分别通过 5/5 和 3/5 轮，长测 P99 为 15.274 / 14.980 ms，超时 29 / 32 帧。下一步把雨湿也推到逐轮通过，复核投射体、着色器安装与切场开销。
- 🟨 [按材质选择 WGSL 的实窗](Docs/决策记录.md#项目材质与单文件包)。16,128 个独立运动体同屏使用内置、湿润、岩石表面。6,000 帧平均 106.10 FPS，P99 为 11.830 ms，4 帧超时。两批合计 39/40 轮过线，第二批背景负载升高。恒等路径满足 2% 目标，默认路径仍待低负载复核。同步预热最慢超过 300 ms。
- 🟨 [项目 PBR 贴图](Docs/决策记录.md#项目材质的纹理数组与法线)。基色、切线法线、金属粗糙度与独立 WGSL 同屏，刚体与蒙皮、运动棋盘、打包与成品回放通过。三模型四级实时阴影的 16,128 / 20,736 档各 6,000 帧 P99 为 11.521 / 16.359 ms，短测通过 19/20 和 2/5 轮，中性贴图的 P50、P95 开销仍待复核。 Core `4c9f23c` [海岸材质实窗](Docs/决策记录.md#天空管线与场景附件) 20,736 档短测通过 4/5 轮，长测 P99 为 16.798 ms，62 帧超期。`b1e5487` [海岸回退](Docs/决策记录.md#混合刚体的阴影与主绘制) 20,736 / 24,336 长测 P99 为 27.280 / 30.446 ms。前者长短测 8 张图存在单通道微差。`90d547b` [复用变换列表](Docs/决策记录.md#混合模型的变换更新)后，`4ae7f7c` [合并遍历](Docs/决策记录.md#刚体范围与实例流)，20,736 档短测通过 5/5，长测 P99 16.996 ms，110 帧超期。24,336 档两次长测 P99 19.769 / 19.630 ms，同一张 512 阴影回读两次未通过。`8877865` [分层回读](Docs/决策记录.md#海岸阴影回读的分层定位)定位到 512 和 1024 阴影下的场景 HDR 差异，投射体矩阵、级联深度及主实例相同。1024 第 0 相位的 10 处变化在最终图不可见。`293bd62` [合并投射体矩阵写入](Docs/决策记录.md#海岸投射体矩阵与设备时间戳)后，两档长测 P99 为 16.353 / 19.133 ms，超期 37 / 473 帧。候选长短测图像一致，20,736 档基线长测有 7 张差异，分层复跑未复现。`1d205db` 记录 24,336 档第四级阴影中位 3.953 ms。两档各 4 个姿态的前三层均为全清屏。`5de9405` [整层与分段剔除](Docs/决策记录.md#方向光空级联与分段投射)后，两档海岸及 24,336 档近中远平台各 6,000 帧 P99 为 12.787 / 14.854 / 15.797 ms，超期 1 / 2 / 18 帧。平台保留每级三模型，最慢 59.203 ms。大档海岸 512 阴影单像素差异复现，严格图像验收未过。`a3e6143` [交错剔除](Docs/决策记录.md#近远交错与方向光索引)后，24,336 档交错长测 P99 从 18.012 降至 16.138 ms，超期从 361 降到 28 帧。连续平台 20 对 P99 回退 2.61%，19 轮过线。三档长短测仍有图像差异。`93658ff` [分层剔除](Docs/决策记录.md#方向光范围分层和尾帧读回)后连续平台相对 8 项版 20 对 P99 降 6.09%，相对原 1,024 项版 +0.65%，区间跨零。交错 40 对 P99 +1.17%，区间跨零，分层版 40 轮达标，单帧超期 7 → 13。三档各 6,000 帧 P99 为 15.346 / 16.231 / 15.042 ms（连续 / 交错 / 海岸），48 张长测最终图相符，保留历史像素差异。上轮单模型 10 万、17.5 万、20 万实窗各 6,000 帧 P99 为 5.411 / 8.868 / 10.186 ms，均无超期。

- 🟨 [刚体打包与阴影区域](Docs/决策记录.md#混合刚体缓冲复用与定长写入)。`82baedd` 复用字节区间，`dc546af` 定长写入后三种布局各五对 CPU 求盒与写入都下降，整帧收益尚未确认。24,336 个独立动态物体、三模型、八材质、四级实时阴影，连续 / 交错 / 海岸长测 P99 为 14.863 / 15.190 / 14.657 ms，合计 7 帧超期，48 张长短测回读一致。单模型三档长测 P99 为 5.758 / 9.676 / 9.978 ms，17.5 万短测配对 P99 回退 4.60%。双向换序复验见下项。
- 🟨 [方向光边缘与连续镜头](Docs/决策记录.md#方向光边缘与连续镜头)。`78bfaa5` 调整默认方向光。24,336 个动态物体三布局各五对，1024² 投影区误差降 32.44% 至 32.59%，相邻帧残差降 10.02% 至 12.49%，区外均下降。313 帧静态几何的同面重投影残差 0.463 → 0.384。连续 / 交错 / 海岸 6,000 帧 P99 为 14.765 / 15.233 / 14.591 ms，超期 1 / 4 / 1 帧。45 / 48 张长短测回读一致，连续布局 3 张同一像素差一级。单线程 10 万、8 线程 17.5 万和 20 万各五轮及长测通过，长测 P99 为 5.842 / 10.040 / 10.135 ms。另测 TAA 跨原点，远处镜头单通道峰值由 28 降至 8。继续查 512² 区外回退、海岸尖峰、长短测微差和变换更新开销，再推进运动矢量、跨区包与材质扩展。
- 🟨 [S2 项目材质后台构建](Docs/决策记录.md#项目材质的后台准备和局部替换)。宿主可显式请求和轮询预热或重载。1024² 六图组仅替换一张时顶层上传从 24 降到 4 MiB，主线程调用中位数从 59.245 降到 1.231 ms。100 个不同 WGSL 版本的离屏首帧 P95 为 414.089 ms，100 次错误保存均保留画面。
- 🟨 [海岸实窗稳态回归](Docs/决策记录.md#项目材质的后台准备和局部替换)。`64df665` 在 16,128 和 20,736 档各 20 轮通过 19 和 16 轮。20,736 档 6,000 帧平均 78.38 FPS，P99 为 14.757 ms，28 帧超时。两档 P99 开销区间上界均超过 2%。
- 🟨 [世界坐标表面函数](xgc/docs/modules/渲染管线.md#大世界中的表面坐标)保留有符号整数单元，支持水平周期图案。[作者雨湿往返](Docs/决策记录.md#表面纹理与世界原点)的 X 向最差帧平均差从 18.386 降到 0.00128 码值。周期边界仍有局部像素差异。
- [ ] 推进反射驱动的参数、依赖与变体缓存、跨设备重建、运动中换材质和两档实窗慢帧复核。分开复核实窗重绘唤醒与交换链取帧、高频保存排队，拆解分区装入时的列搬运、索引和宿主核对，保持五轮逐轮复验。按[下次联验](xgc/acceptance/开放世界.md#跨区样板的下一次联验)沿用[石廊实窗配对与设备记录](xgc/bench/README.md#设备时间与静态分组)，对照相邻正常帧与慢帧在换区后的可见性、实例重建、线程与设备空档。跟踪第 25 步贴图首访及工作集峰值，测量贴图按预算装入与回收，将休眠进度从 1 条扩到 10,000 条。

### 编辑器 UI 框架重构

[执行计划与 Goal 启动指令](xgc/acceptance/m3-mouse/编辑器框架重构.md) / [任务顺序](Docs/差距分析.md#编辑器-ui-框架重构) / [进度读法](xgc/acceptance/m3-mouse/编辑器框架重构.md#进度与交接)

当前任务为 UI01，待启动。先[核对编辑器分支](xgc/acceptance/m3-mouse/编辑器框架重构.md#接入已有成果)，按[四个同步点](xgc/acceptance/m3-mouse/编辑器框架重构.md#四个同步点)对接 Core。原有提交和面板的历史勾选不计入。

#### 基线、拆除与反射

- [ ] [UI01 冻结行为和性能基线](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui01-冻结行为和性能基线)
- [ ] [UI02 锁定回归并拆除旧框架](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui02-锁定回归并拆除旧框架)
- [ ] [UI03 复用反射类型与方法](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui03-复用反射类型与方法)
- [ ] [UI04 控件树与实例反射](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui04-控件树与实例反射)

#### 窗口与绘制

- [ ] [UI05 原生窗口与共享设备](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui05-原生窗口与共享设备)
- [ ] [UI06 布局与局部更新](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui06-布局与局部更新)
- [ ] [UI07 绘制与视口纹理](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui07-绘制与视口纹理)
- [ ] [UI08 文字与字形回退](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui08-文字与字形回退)

#### 交互与真实编辑

- [ ] [UI09 焦点与事件路由](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui09-焦点与事件路由)
- [ ] [UI10 主题与通用控件](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui10-主题与通用控件)
- [ ] [UI11 反射检查与属性编辑](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui11-反射检查与属性编辑)
- [ ] [UI12 以真实工程验证最短编辑流程](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui12-以真实工程验证最短编辑流程)

#### 工作区与应用入口

- [ ] [UI13 统一工作区与停靠树](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui13-统一工作区与停靠树)
- [ ] [UI14 原生浮窗与个人布局](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui14-原生浮窗与个人布局)
- [ ] [UI15 接通唯一编辑器入口](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui15-接通唯一编辑器入口)
- [ ] [UI16 双视口与试玩时钟](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui16-双视口与试玩时钟)

#### 编辑器功能迁移

- [ ] [UI17 层级与场景操作](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui17-层级与场景操作)
- [ ] [UI18 Inspector 与编辑事务](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui18-inspector-与编辑事务)
- [ ] [UI19 资源查找与导入](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui19-资源查找与导入)
- [ ] [UI20 资源预览与预制体](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui20-资源预览与预制体)
- [ ] [UI21 工程与场景生命周期](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui21-工程与场景生命周期)
- [ ] [UI22 偏好与构建工作流](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui22-偏好与构建工作流)
- [ ] [UI23 日志与诊断工具](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui23-日志与诊断工具)

#### 探针与依赖复核

- [ ] [UI24 恢复测试及实窗探针](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui24-恢复测试及实窗探针)
- [ ] [UI25 复核依赖与数据格式](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui25-复核依赖与数据格式)
- [ ] [UI26 固化依赖门禁](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui26-固化依赖门禁)

#### 整体验收与交付

- [ ] [UI27 全量操作与三档复核](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui27-全量操作与三档复核)
- [ ] [UI28 同机性能与呈现复测](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui28-同机性能与呈现复测)
- [ ] [UI29 干净构建与交付回归](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui29-干净构建与交付回归)
- [ ] [UI30 合入与远端核验](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui30-合入与远端核验)

### 编辑器面板

- [x] [56 张基线截图逐图评审与可视化工具盘点](https://github.com/ZC-yycc/XGameEngine/blob/4de91ffbde160a397f05dd78c96918a06f7470ed/Docs/差距分析.md#逐图评审)
- [x] [属性栏添加组件、分类搜索、重复保护与单步撤销](xgc/acceptance/m3-mouse/README.md#添加组件)
- [x] [Inspector 锁定、编辑和运行目标隔离、移除父级保持姿态](xgc/acceptance/m3-mouse/README.md#属性目标锁定)
- [x] [Inspector 共有字段、混合值对照、基础字段重置和连续拖动撤销](xgc/acceptance/m3-mouse/README.md#共有字段与重置)
- [x] [Inspector 双击文件定位、同名资源消歧与返回](xgc/acceptance/m3-mouse/README.md#双击引用定位)
- [x] [Occlusion 双机位视锥剔除、组索引与实例定位](xgc/acceptance/m3-mouse/README.md#视锥剔除检查)
- [x] [属性折叠、列宽、字段详情与预制体单字段还原](xgc/acceptance/m3-mouse/README.md#字段详情与还原)
- [x] [材质有效值、来源和独立覆盖](xgc/acceptance/m3-mouse/README.md#材质参数覆盖)
- [x] [层级搜索、编号、父级跳转与返回](xgc/acceptance/m3-mouse/README.md#层级搜索与返回)
- [x] [普通对象与预制体的分支删除、取消和撤销](xgc/acceptance/m3-mouse/README.md#分支删除)
- [x] [层级多选、整组改父级、拖回场景根与撤销](xgc/acceptance/m3-mouse/README.md#多选与改父级)
- [x] [场景根、行内改名和未提交名称的找回](xgc/acceptance/m3-mouse/README.md#场景根和行内改名)
- [x] [Scene 临时显隐与拾取锁、双视口粒子和属性预览隔离](xgc/acceptance/m3-mouse/README.md#场景显隐与拾取锁)
- [x] [层级中的预制体根、覆盖和来源定位](xgc/acceptance/m3-mouse/README.md#预制体实例与来源)
- [x] [层级空白处新建、粘贴与添加模型](xgc/acceptance/m3-mouse/README.md#层级空白处创建)
- [x] [音源参数试听与运行时增益](xgc/acceptance/m3-mouse/README.md#音频绑定与独立试听)
- [x] [相机画中画、视锥与画幅切换](xgc/acceptance/m3-mouse/README.md#相机画中画与视锥)
- [x] [刚体类型、形状参数与碰撞范围聚焦](xgc/acceptance/m3-mouse/README.md#刚体与碰撞范围)
- [x] [原生组件字段、插件来源、启动授权与当前场景定位](xgc/acceptance/m3-mouse/README.md#插件来源与启动授权)
- [x] [粒子参数、固定种子重播与独立预览](xgc/acceptance/m3-mouse/README.md#粒子编辑与独立预览)
- [x] [HUD 画布、锚点与示例译文排版](xgc/acceptance/m3-mouse/README.md#hud-画布与六语排版)
- [x] [编辑器英语首选项、多语言内容与 HUD 按钮命中、焦点顺序及脚本绑定](xgc/acceptance/m3-mouse/README.md#编辑器语言与按钮交互)
- [x] [Unity 窗口逐项对照与 UE 暗色视觉约定](Docs/差距分析.md#unity-窗口与-ue-视觉)
- [x] [底部和右侧停靠、偏好、工程清单查看、场景列表、Windows 构建与日志并排详情](xgc/acceptance/m3-mouse/README.md#工作窗口)
- [x] [Scene 与 Game 同屏、游戏画幅、输入焦点、暂停单步与停止恢复](xgc/acceptance/m3-mouse/README.md#scene-与-game)
- [x] [搭关与调试布局、工作区反馈、个人布局保存和重启恢复](xgc/acceptance/m3-mouse/README.md#个人布局)
- [x] [个人吸附步长、导航灵敏度、场景快捷键与默认值恢复](xgc/acceptance/m3-mouse/README.md#场景工具偏好)
- [x] [场景局部与世界轴、分支中心与枢轴、旋转环、缩放倍率与取消](xgc/acceptance/m3-mouse/README.md#场景变换手柄)
- [x] [观察机位历史、最大化恢复、六向角轴、正交投影和世界网格](xgc/acceptance/m3-mouse/README.md#观察机位与网格)
- [x] [Scene 基色、世界法线、金属度、粗糙度和 UV 棋盘格](xgc/acceptance/m3-mouse/README.md#场景着色检查)
- [x] [Gizmos 组件筛选、图标、选择轮廓与线框、灯光、音源、相机和暂停碰撞检查](xgc/acceptance/m3-mouse/README.md#场景辅助线与暂停碰撞)
- [x] [试玩工具栏、输入释放、暂停与单步快捷键、步号和最近事件](xgc/acceptance/m3-mouse/README.md#试玩控制)
- [x] [Game 画幅、像素检视与平移、HUD 安全区和 Gizmos 入口](xgc/acceptance/m3-mouse/README.md#游戏画幅与安全区)
- [x] [暂停快照、编辑草稿逐字段对照、查找与复制](xgc/acceptance/m3-mouse/README.md#暂停字段对照)
- [x] [试玩控制与游戏内玩家设置隔离](xgc/acceptance/m3-mouse/README.md#试玩与玩家菜单隔离)
- [x] [Play Log 插件拒载、直接依赖、只读复核与复制报告](xgc/acceptance/m3-mouse/README.md#play-诊断与热重载)
- [x] [Play Log 热重载版本、逐槽定位与报错行留存](xgc/acceptance/m3-mouse/README.md#play-诊断与热重载)
- [x] [Play Log 磁盘比对、源码刷新与外部编辑器定位](xgc/acceptance/m3-mouse/README.md#play-诊断与热重载)
- [x] [Play Log 未解决脚本错误计数、清空历史与恢复步](xgc/acceptance/m3-mouse/README.md#play-诊断与热重载)
- [x] [Play Log 来源、严重度、记录详情与双击返回](xgc/acceptance/m3-mouse/README.md#play-诊断与热重载)
- [x] [Stats 双视图统计、冻结与 Profiler 逐帧检查](xgc/acceptance/m3-mouse/README.md#游戏统计与选帧)
- [x] [工程名、画面与质量设置写入、冲突保护和整包画面对照](xgc/acceptance/m3-mouse/README.md#工程设置)
- [x] [输入映射选取与预览、物理层、内容目录和搜索顺序编辑与整包回读](xgc/acceptance/m3-mouse/README.md#工程设置)
- [x] [Windows 构建配置复用、依赖定位、阶段进度、启动复验、产物差异和旧包保护](xgc/acceptance/m3-mouse/README.md#windows-构建配置)
- [x] [Build Profiles 体检字段定位、过期引用拒绝与跨关草稿保护](xgc/acceptance/m3-mouse/README.md#windows-构建配置)
- [x] [设置、场景列表和构建页签重排、跨区移动、最大化与四列布局](xgc/acceptance/m3-mouse/README.md#个人布局)
- [x] [Hierarchy、Inspector、Content Browser 和 Play Log 独立停靠、找回和重启复位](xgc/acceptance/m3-mouse/README.md#个人布局)
- [ ] [专用分区移动与放大、Scene 工具、Gizmos 和 Stats 工作窗口](Docs/差距分析.md#unity-窗口与-ue-视觉)
- [x] [Content Browser 目录、收藏、多类型检索、同名消歧与模型材质缩略图](xgc/acceptance/m3-mouse/README.md#资源目录与缩略图)
- [x] [Content Browser 完整检索、清除后返回选中行与 GUID 移动复查](xgc/acceptance/m3-mouse/README.md#资源目录与缩略图)
- [x] [Dependencies 双向查看 glTF 外链、Lua 字面量、字段引用及缺失恢复](xgc/acceptance/m3-mouse/README.md#文件依赖检查)
- [x] [Asset Import 后台导入、按依赖增量重建、失败恢复与另存 GLB 或材质](xgc/acceptance/m3-mouse/README.md#模型和材质导入)
- [x] [预制体卡片与 Scene 拖放、落点预览、取消和换源保护](xgc/acceptance/m3-mouse/README.md#从资源放置预制体)
- [x] [Resource Picker 停靠与找回、绑定目标校验和模型名称草稿保护](xgc/acceptance/m3-mouse/README.md#资源选择工作窗口)
- [x] [材质球与目标网格受光对照、覆盖来源及刷新恢复](xgc/acceptance/m3-mouse/README.md#材质受光对照)
- [x] [模型尺寸、标尺、剪辑预览与拾取复验](xgc/acceptance/m3-mouse/README.md#模型比例与剪辑)
- [x] [脚本只读全文、长行查找、错误定位和刷新](xgc/acceptance/m3-mouse/README.md#展开脚本源码)
- [x] [波形时间刻度、区间试听和设备播放头](xgc/acceptance/m3-mouse/README.md#音频区间试听)
- [x] [资源反查、预制体来源链、脚本槽位核对与返回](xgc/acceptance/m3-mouse/README.md#资源引用分组与返回)
- [x] [预制体写回窗口、共享实例和依赖变体核对](xgc/acceptance/m3-apply/README.md#写回预览与确认)
- [x] [预制体根坐标、悬浮预览与精确放置](xgc/acceptance/m3-mouse/README.md#从资源放置预制体)
- [ ] [工程与交付交互](Docs/差距分析.md#工程与交付)
- [ ] [布局、运行预览与诊断恢复](Docs/差距分析.md#运行与诊断)
- [ ] [资源依赖、内容创作、运行分析与回放工具](Docs/差距分析.md#尚缺的可视化工具)

### 验收状态

- [x] [M1 Agent 执行与回放](xgc/acceptance/m1/README.md)
- [x] [M2 三关项目与固定步验收工具](xgc/acceptance/m2-course/README.md)
- [x] [M3 预制体写回](xgc/acceptance/m3-apply/README.md)与[实窗编辑](xgc/acceptance/m3-mouse/README.md)
- [x] [M4 脚本绑定](Docs/脚本API.md)与[装载失败回滚](xgc/acceptance/m4-scene-failure/README.md)
- [x] [M5 同机微基准](xgc/bench/README.md)与[六场景联合验收工具](xgc/acceptance/README.md#六场景中档联合验收)
- [ ] [M3 连续提交的显示延迟超限与复验](xgc/acceptance/s6/README.md#连续提交与超限复现)
- [ ] [M5 六场景同版本、同批中档与发布档验收，含首次进入分区](xgc/acceptance/README.md#六场景中档联合验收)
- [ ] [M1 缺 12 月 9 日 200 行原始回包与 token 账本，暂缓](xgc/acceptance/m1/README.md)
- [ ] [M6 第二台物理机复验暂缓，正式签发与接收端验签另验](xgc/acceptance/m6-real/README.md#跨构建机增量复验)

早期阶段详见 [2026-12-28 首次切换时的原始台账](https://github.com/ZC-yycc/XGameEngine/blob/5999f028b578facf2f90500ec2324182918f0021/ROADMAP.md)。
