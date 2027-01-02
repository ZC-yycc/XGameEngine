# 快档性能回归

[工作流](../../.github/workflows/xgc.yml)在 PR 比较目标分支提交与合并结果，在 master 推送时比较推送前后的提交。手动运行和第一次创建分支时没有前一提交，保留单元测试与吞吐日志。工作流仍固定使用 Rust 1.95.0。托管机不执行 GPU 采样。

[比较脚本](gate.py)先在两个独立工作区完成 Release 构建，从 Cargo 返回值取测试程序。每项基准跑五对独立进程，奇数轮先基线，偶数轮先候选。每个进程提供九个样本，检查唯一成功结果、工作量及样本中位数。三项 M0、M5 命令事务与二进制快照各预热两次，物理预热 16 步。M5 哈希按批计时，脚本分发按帧计时后分组取均值。取每对候选与基线中位耗时之比，再对五个比值取中位。超过 1.05 时对调顺序追加五对，复测仍超过 1.05 时作业失败。未执行测试、测试失败或两套构建实际共用一个可执行文件也会报错。

| 项目 | 已校准的本机目标 | 负载校验 |
|---|---:|---|
| [query_1m_reads](../crates/xgc-world/tests/m0_bench.rs) | 1 ms | 一百万次访问与字段总和 |
| [transform_100k](../crates/xgc-sim/tests/m0_bench.rs) | 2 ms | 十万实体、16 层深度，逐轮改根位置后校验每个节点 |
| [schema_export](../crates/xgc-xtask/tests/m0_bench.rs) | 50 ms | 实际注册表类型数、字段和 JSON 内容 |
| [command_10k](../crates/xgc-world/tests/command_10k.rs) | 5 ms | 一万实体各写一次位置，核对逆命令数、变换脏登记数、逐行位置和版本、撤销前后哈希 |
| [snapshot_10k](../crates/xgc-store/tests/snapshot_10k.rs) | 20 ms | 一万实体、三万组件、902,113 字节，逐字节核对并恢复全部实体 |
| [script_dispatch_10k](../crates/xgc-script/tests/script_dispatch_10k.rs) | 500 µs | 一万实体各挂载一次同一 Lua 批模块，逐帧核对位置、修订号和变换脏键数 |
| [physics_5k](../crates/xgc-sim/tests/physics_5k.rs) | 4 ms | 5,000 个动态盒逐步验位移和速度，25 次求解、零跳过、零睡眠 |
| [import_1gb](../crates/xgc-render/tests/import_1gb.rs) | 60 s、四线程 | 64 个 GLB 共 1,074,020,864 B，核对几何和 1 GiB 解码像素，实测四个解码线程 |
| [render_submit_100k](../crates/xgc-render/tests/render_submit_100k.rs) | 1.5 ms、最多 500 次绘制 | 真机移动相机，十万实例全可见，主场景和色调映射各画一次，核对两机位回读 |
| [hash_100k](../crates/xgc-world/tests/hash_100k.rs) | 1 ms | 十万实体各有变换和速度，核对初值与修改末行后的旧版哈希 |

本表的绝对目标取自 XGC 设计基线 §13.3，来源和通用规则见[测量与判定](../acceptance/README.md#测量与判定)。托管 CI 运行九项 CPU 基准，显卡机另跑渲染提交。两组均用同机配对变化判回归，另对各项 M5 检查候选各进程中位数的中位数，超过表中预算即失败。报告写在 `bench/results/<候选提交>.json`，包含实际提交号、编译器、各轮原始纳秒数与复测结论。工作流保留报告供下载，包括因持续退化而失败的结果。十项微基准的结果与中档场景、发布档分开验收。

## 四线程资产导入

2026-12-27 在 Windows、Rust 1.95.0、Release、相同 CPU 亲和掩码 `0xf000` 下交替运行 `06a1eca` 和 `e54329c`。两边共用 [S5 的 GLB 生成器](../crates/xgc-render/tests/support/textured_glb.rs)。每轮只生成一次 64 个独立模型，内嵌 2048×2048 PNG。实际源文件合计 1,074,020,864 B，解码后 1,073,741,824 B。每个进程执行九次，每次新建空 `MeshCache`，计时从 `scene_bounds` 入口到返回，包含路径解析、读盘、网格解析、法线生成、PNG 解码、缓存写入和包围盒合并。文件系统缓存未清空。

| 同机对照 | 改前中位与区间（ms） | 改后中位与区间（ms） | 改后最长一次（ms） | 配对变化 |
|---|---:|---:|---:|---:|
| [第一轮五对](evidence/e54329c.json) | 715.71（711.39–952.57） | 387.30（385.69–391.52） | 575.02 | −45.94% |
| [第二轮五对](evidence/e54329c-repeat.json) | 718.81（711.02–1,039.71） | 387.46（384.57–396.74） | 854.82 | −46.13% |

读盘和解码按首次出现顺序分给最多四个工作线程。每个线程通过零容量通道交付结果，缓存按原调用顺序接收。这样能保留首个错误、帧内固定和淘汰顺序，提前返回也能关闭所有通道。场景取景、绘制前材质合成和根运动库共用这一入口。只有一个待导入模型时直接读取。后台流式预取与 GPU 上传不参与这次并行。

计时外检查每份网格的顶点、索引、UV、法线和所有像素。探针为回读暂时调大缓存预算，确认未淘汰，产品仍用默认预算。用实际 RGBA8 缓冲分配记录线程数，每次要求恰好 64 次，旧版实测一线程，候选必须为四线程。源文件生成、GPU 上传、离线压缩转码和发布包写盘不计入模型导入。第一次准备时两张 PNG 未通过校验，整批废弃，原因未确定。重新生成的 64 份输入通过独立的 PNG 数据块 CRC 和 zlib 解压检查。两轮正式对照各自重新生成，导入后逐像素验算。文中只列完整通过的两轮数据。

按[本机复跑](#本机复跑)操作，在两次 `bench/gate.py` 调用都加 `--import-only` 可只跑本项。需要约 1.1 GB 临时磁盘空间。未带筛选时默认执行九项 CPU 基准。

## 十万实例渲染提交

2026-12-27 在 Windows、Rust 1.98.1、Vulkan / RTX 2060 上对照 `732974f` 与 `f46dfbc`。每个进程预热四帧、计九帧，1280×720 离屏。400×250 个立方体共享网格、按位置改变基色，相机逐帧横移。计时从 `Renderer::render` 入口到返回，含可见性、编码、提交和帧尾处理。每帧等队列完成，等待和像素回读都在计时外。此项只覆盖静态单模型的稳态 CPU 提交，不含首帧、LOD、动态变形、阴影、窗口呈现或 GPU 帧时。

| 记录 | 改前中位 | 改后中位 | 改后单帧最大 | 配对变化 |
|---|---:|---:|---:|---:|
| [第一轮五对](evidence/f46dfbc.json) | 29.1542 ms | 0.2848 ms | 0.3566 ms | −99.01% |
| [第二轮五对](evidence/f46dfbc-repeat.json) | 29.1985 ms | 0.2855 ms | 0.3407 ms | −99.02% |

每个计时帧都提交十万实例，剔除零个。固定两次绘制，比设计上限更严。首末计时帧的 RGBA8 哈希分别为 `57299397d45141f0`、`350c110916b1ee3a`，两版本各进程一致。另将相机移到全剔除位置并移回，要求零次几何绘制后恢复全部实例和逐字节相同的画面。

没有 LOD 的静态网格列表与相机位置无关。原先移动相机每帧重建列表，反而在原地改材质或切换到同修订号世界时仍会复用旧颜色。现在按含网格的原型逐一比较列版本，在可写借用时失效，选择变化也重建。主通道和方向光阴影都按绘制表的代次识别实例缓冲，机位变化仍各自更新可见索引。仅在全部候选共用已驻留模型时省去距离预取扫描。

复跑 [S1 静态城](../acceptance/s1/README.md)的 50k 和 200k 两档，各预热三帧、采二十帧，开启 GPU 时间戳。设备、场景、绘制调用、提交量和像素证据逐项匹配[既有基线](../acceptance/s1/evidence/s1-visibility-20261226.json)的 `after50g` 和 `after1`。主通道分别提交 50,000 和 160,472 个实例，四级方向光阴影合计分别提交 137,502 和 333,376 个实例。

按[本机复跑](#本机复跑)操作，在两次 `bench/gate.py` 调用都加 `--render-submit`，并为显卡组另传 `--out bench/results/gpu`。托管 CI 运行[缓存回归](../crates/xgc-render/src/renderer/static_tests.rs)并按原始样本重算两份报告。显卡机另跑[材质和变换回读](../crates/xgc-render/tests/static_edits.rs)。

## 五千动态盒物理步

[物理微基准](../crates/xgc-sim/tests/physics_5k.rs)按 100 × 50 网格分开放置 5,000 个动态盒，间距 3 米，初始高度 20 至 26 米。单线程每步推进 1/60 秒。计时覆盖 `RapierWorld::step` 的建体检查、求解、查询结构更新、事件发布、位置和速度写回。预热 16 步后测九个单步，首次建体在预热期完成。每步在计时外检查 5,000 个实体的变换脏键数、逐行高度下降、水平位置不变，以及竖直速度等于重力乘累计时间。25 步全部调用求解器，未跳步、未睡眠、无接触。接触与静止后的性能由下方 S2 独立验证。

[默认调度](../crates/xgc-sim/src/schedule.rs)原先对动态体积分重力、移动和夹地，随后又用 Rapier 结果覆盖。现已移除重复的重力和隐式地面系统。速度查询按原型跳过角色，只向普通实体和运动学体开放可写位置。动态刚体按场景碰撞几何和会话重力求解，重力改变时唤醒睡眠体。恢复快照可以保留世界修订号却换掉全部实体句柄，因此建体表按实体行与刚体列的代际检查。取走或归还刚体列、变换列时，建体表也会重新检查。签名一致时同步记录已查代际，避免无关结构编辑让后续每步都扫描和排序刚体。[七项回归](../crates/xgc-sim/tests/body_step.rs)在改动前全部失败。

2026-12-27 本机 i7-10700、Windows、Rust 1.98.1 Release，亲和掩码 `0x0f00`。每组五对独立进程，区间为各进程中位数的最小值和最大值。

| 记录 | 改前 `2b5a766` 中位（区间） | 改后 `1abecd4` 中位（区间） | 配对变化 |
|---|---:|---:|---:|
| [首测](evidence/1abecd4.json) | 2.6070 ms（2.6012–2.6201） | 2.6280 ms（2.5502–2.6926） | +0.93% |
| [复测](evidence/1abecd4-repeat.json) | 2.6086 ms（2.5966–2.6236） | 2.6162 ms（2.6097–2.6516） | +0.40% |

两版都在 4 ms 内，持续运动时的单步差异在 1% 内。同期其余七项变化介于 −2.12% 和 +3.46% 之间。

另用相同亲和掩码对[中档物理场](../crates/xgc-sim/tests/physics_yard.rs)跑[五对独立进程](evidence/1abecd4-s2.txt)。5,000 个动态盒与 20,000 个静态体预热 18 步后各测 24 步，此时 p99 取样本最大值。两版初始哈希均为 `7918e27c891574d5`，落地后与末步均为 `d7fe20bac91574d5`，采样段均为零分配。

| S2 物理场 | 改前五轮中位 | 改后五轮中位 |
|---|---:|---:|
| 完整固定步 p99 | 4.911 ms | 0.696 ms |
| 单独执行 Rapier 准备和运行 p99 | 0.223 ms | 0.224 ms |
| 内存组场到首次固定步 | 114.328 ms | 116.412 ms |

S2 的收益集中在落地后的完整调度，配对中位下降 86.38%。此处只采集 CPU 场景。[带几何的离屏结果](../acceptance/s2/README.md)单列。

## 万实体脚本分发

[分发基准](../crates/xgc-script/tests/script_dispatch_10k.rs)以 1/60 秒步长调用完整的 `ScriptRuntime::run_frame`。每帧执行一次 Lua 回调，按成员序号和帧号用 `set_vec3_formula` 写入一万行位置。预热 32 帧后，每 16 帧为一组，取九组每帧平均耗时的中位数。每帧在计时外核对全部位置、世界与各实体的修订号、变换脏键数及脚本错误。此项只度量稳态批模块，首次编译挂载和逐实体脚本不在计时内。

原先数组和公式复用同一份定位结果，数组写入后公式仍可能命中另一批成员的行号。现在[位置写入](../crates/xgc-world/src/field_edit.rs)按同一套成员顺序、层级和脚本代际验证，全部通过后才缓存行号。借走变换列时清除缓存。Lua 表和无表公式共用一份表达式，数组三列验证通过后才更新待写值。纯批模块只在挂载代际变化时重新检查所有挂载。[脚本回归](../crates/xgc-script/tests/batch_dispatch.rs)覆盖交替批次、失败重试、借列、重复挂载、多列修改和 Lua 捕获错误后的写入，[世界回归](../crates/xgc-world/tests/commands.rs)覆盖多列与并行查询对挂载代际的影响。

2026-12-27 本机 i7-10700、Windows、Rust 1.98.1 Release，进程亲和掩码 `0x0f00`。每组五对独立进程，区间为各进程中位数的最小值和最大值。

| 记录 | 改前 `06b0aff` 中位（区间） | 改后 `08cb97f` 中位（区间） | 配对变化 |
|---|---:|---:|---:|
| [首测](evidence/08cb97f.json) | 166.943 µs（166.262–170.868） | 68.331 µs（67.912–68.900） | −59.15% |
| [复测](evidence/08cb97f-repeat.json) | 166.893 µs（165.975–171.981） | 68.293 µs（68.068–69.268） | −58.99% |

两个版本均在 500 µs 内。同期其余六项配对变化在 −2.82% 至 +1.87% 之间。

另用 `08cb97f` 在同一亲和掩码下串行运行五次 [S4 脚本城](../crates/xgc-host/tests/script_city.rs)的 `script_city_batch_10k`。[五轮输出](evidence/08cb97f-s4.txt)中，宿主固定步与单独脚本阶段的 p99 中位分别为 0.151 ms 和 0.128 ms，从恢复世界到首次固定步的中位为 13.921 ms。两条执行路径在 272 步后均得到 `ddb35c3a8cba6fe5`。宿主再跑 30 步，当前线程每帧仍有 49 次 Rust 分配、2,648 B，终态 `95151c3a8cba6fe5`。此处未重测带几何的 GPU 场景。

## 万实体二进制快照

从运行中的 `World` 调用 `encode_world(&world.world_data())`。计时包含生成完整世界文档、编码 XGCB v9 和释放中间文档，不包含写盘与恢复。每个实体都有变换、速度和名称。每轮在世界修订号不变的情况下交替修改末行速度，用类型化输入独立构造预期文档。计时结束后先核对所有字节，再经播放器使用的 `restore_world_binary` 还原，逐行对照 ID、修订号和全部字段，并校验下一实体 ID、环境与状态哈希。

[世界导出](../crates/xgc-world/src/data.rs)按本次可见的列读取完整持久字段声明，按组件 ID 排序，每种布局只做一次。输出保留字段声明顺序与实体 ID 顺序。单行导出使用同一份取值逻辑。哈希会排除部分作者字段，且并行写视图可以临时取走列，因此导出布局只借用到本次读取结束。[回归](../crates/xgc-world/tests/world_data.rs)在删除并复用槽位后核对两个布局中的 16 个实体。旧实现复制测试组件 16 次、读取字段声明 16 次，改后分别为 0 次和 2 次。

2026-12-27 本机 i7-10700、Windows、Rust 1.98.1 Release，进程亲和掩码 `0x0f00`。每组五对独立进程，区间为各进程中位数的最小值和最大值。

| 记录 | 改前 `71c6254` 中位（区间） | 改后 `89d38e7` 中位（区间） | 配对变化 |
|---|---:|---:|---:|
| [首测](evidence/89d38e7.json) | 22.5885 ms（22.4187–22.6497） | 8.9430 ms（8.7528–8.9974） | −60.43% |
| [复测](evidence/89d38e7-repeat.json) | 22.3423 ms（22.1036–22.4273） | 8.8692 ms（8.7536–9.0260） | −60.24% |

两组改前均超出 20 ms，改后 90 次采样最多 10.0204 ms。其余五项基准的配对变化均在 1.4% 以内。

## 一万条字段命令

计时从 `World::plan` 接手一万条 `SetField` 开始，到 `World::apply` 返回结束。每个实体有变换与速度两个组件，写入不同的位置。每轮计时前清空上轮的变换脏登记并准备命令。规划、校验、写列、生成逆命令和提交版本都在计时内。计时后检查一万条命令、一万条逆命令和一万次脏登记，逐行核对变换和实体版本，再撤销整笔交易并核对初始状态哈希。

原规划器为通过校验的命令另建等长数组，且会在读实体前重复查找 ID。现在按输入顺序在原数组上筛选，读取实体或预演快照时判断是否存在。同一计划已删除的实体仍优先报告删除诊断。[回归](../crates/xgc-world/tests/commands.rs)在旧版因数组地址改变失败，同时覆盖错误之间的有效命令、诊断顺序和无效计划整笔拒绝。

2026-12-26 本机 i7-10700、Windows、Rust 1.98.1 Release，进程亲和掩码 `0x0f00`。两组各五对进程，区间取各进程中位数的最小值到最大值，变化取逐对耗时比的中位数。

| 记录 | 改前 `67ddeae` 中位（区间） | 改后 `3defd4d` 中位（区间） | 配对变化 |
|---|---:|---:|---:|
| [首测](evidence/3defd4d.json) | 2.3700 ms（2.2187–2.4417） | 2.1225 ms（2.0796–2.1733） | −9.14% |
| [复测](evidence/3defd4d-repeat.json) | 2.3481 ms（2.1689–2.4106） | 2.1103 ms（2.1018–2.1781） | −10.49% |

两个版本均在 5 ms 内。同期三项 M0 与无写入哈希的配对变化均小于 5%。

## 无写入时的状态哈希

`World::state_hash` 维持按实体 ID、组件 ID、字段声明顺序的整表计算。首次计算后，只要没有可变访问就复用结果。类型化查询、并行写视图和相同版本的快照恢复都可能改值，版本号无法判定缓存是否有效。列存储在交出可变引用时清空缓存，即使调用方最终没有改值也会重算。只允许内建值列和项目 f32 列复用，实际类型来自内建注册清单。外部组件可以通过共享引用修改字段，含此类列的世界每次重新计算。

首次哈希发生在写视图借出列期间时，原实现会永久缓存残缺的字段布局。归还后 Debug 在列数断言处失败，Release 漏算该列。[回归](../crates/xgc-world/tests/hash.rs)覆盖借出前已算过和未算过两种顺序。现在借出前固定完整布局，借出期间只混入世界仍可读的列。

[零分配回归](../crates/xgc-sim/tests/hash_allocation.rs)对动画层、动画状态机和 LOD 各建 128 个实体。预热后每轮交换末行的一个字段，验证状态哈希改变、再次读取一致、换回原值恢复旧版哈希。Debug 和 Release 各测 60 轮，重算与复用合计均为 0 次分配、0 B。

测量先检查十万实体和两个状态哈希，连续翻倍探测批量，计时达到 1 ms 或每批 1,048,576 次时停止。九批观测各自除以调用数，取中位。另做九次回写末行后完整重算，每次检查结果。`batch_ns` 是每批总耗时，`dirty_ns` 是每次重算耗时，只有未写入时的单次读取参与 1 ms 判定。

2026-12-26 本机 i7-10700、Windows、Rust 1.98.1 Release，进程亲和掩码 `0x0f00`。在 `10b2ef6` 的独立检出中只加入候选的哈希测试，和 `aa01afb` 交替跑五对。[原始记录](evidence/aa01afb.json)保留每轮批量、九次样本和修改后的完整重算耗时。

| 十万实体 | 改前中位（区间） | 改后中位（区间） |
|---|---:|---:|
| 无写入，单次读取 | 7.1832 ms（7.0454–7.4392） | 3.007 ns（2.944–3.008） |
| 末行改值后完整重算 | 7.1090 ms（6.9385–7.5308） | 7.0086 ms（6.9296–7.1804） |

无写入读取通过 1 ms 预算。完整重算的配对变化为 −0.97%，在噪声范围内。有写入的帧仍会扫描全部实体。三项 M0 的同机配对变化分别为 +1.34%、−3.37%、+0.54%，均未触发复测。

## 三引擎实窗负载对照

在 Windows 的 `xgc/` 目录运行。需要带 Vulkan 的独显、Rust 1.95.0、Unity 6000.5.9f1 及 Windows Mono 构建支持、Godot 4.7.2 及同版本 Windows 导出模板、Python 3.12 和 Pillow。两个外部工程在 [测试目录](engines) 下的 `results/` 内构建。不要同时运行其他基准。测量时保持测试窗口可见，不要调整窗口大小。

```powershell
cargo +1.95.0 build --locked --release -p xgc-player --example grid_bench
./bench/engines/build-unity.ps1 -Editor 'E:/UnityHub/Unity Engine/6000.5.9f1/Editor/Unity.exe'
./bench/engines/build-godot.ps1 -Editor 'E:/Godot/Godot_v4.7.2-stable_win64_console.exe'
python -B -X utf8 bench/engines/test_grid.py
python -B -X utf8 bench/engines/run.py grid 1000 10000 20000 30000 40000 50000 75000s 100000s 100000b 200000b 500000b 1000000b --warm 24 --frames 100 --rounds 5
python -B -X utf8 bench/engines/analyze.py grid
```

[调度器](engines/run.py)逐轮轮换首个引擎。每个进程依次跑完整张表，下一轮用新进程。复跑时换一个批名，避免覆盖失败样本。数字默认同时跑独立静态和动态物体，后缀 `s`、`d`、`b` 分别只跑独立静态、独立动态和批量静态。在命令末尾追加 `--engines godot` 等可单独测边界。高负载先用少量帧试跑，超过单次提交容量可能导致进程退出。

- 输入表按行给出数量、模式、列数、行数、预热帧数和计时帧数。单层网格间距 1，立方体边长 0.72，中心在原点附近。相机距离等于行数，垂直视场角 60°，每 60 帧左右往返一次。动态档每 24 帧按物体序号错相上下移动，最大偏移 0.12。均用 1280×720、Vulkan、单方向光、共享网格和材质，关闭阴影、多重采样和垂直同步。
- [XGC](../crates/xgc-player/examples/grid_bench.rs)、[Unity](engines/GridBench.cs) 和 [Godot](engines/godot/grid.gd) 从相邻两次更新开始计时。包含前一帧变换、引擎渲染和等待，排除建场景、预热、末尾截图和写盘。GPU 与 CPU 可重叠。此值用于估算吞吐量，不能推算显示器实际显示的帧数或输入延迟。
- 每份 CSV 首行是对象构造微秒数和截图帧场景绘制次数，Unity 未取到绘制次数，记为 −1。后续各行是帧间隔与更新函数耗时，单位为微秒。更新函数不含引擎随后执行的层级传播，Unity 批量档在函数中提交实例。工作集取 100 ms 轮询所见进程累计峰值，含读回和初始化，不等于单个档位内存或显存。
- [汇总器](engines/analyze.py)检查每轮的输入表、设备、帧数与固定相位截图。将亮度超过 12 的像素作为前景，检查覆盖量及三边两两差异，差异超过全屏 1% 时拒收。此检查只验证投影和覆盖，光照与色调映射由各引擎实现。输出 `samples.jsonl` 和 `summary.csv`。轮内 FPS 为帧数除以实测总时长，百分位取排序后向上取整的秩。跨轮按指标分别取中位数和范围，另报 P95 进入 60 或 30 FPS 预算的轮数。

本机结果与适用范围见[实测记录](../../Docs/决策记录.md#三引擎实窗负载)。快档 CPU 提交预算和六场景验收仍各自独立。

### 只测 XGC 并行

在 `xgc/` 构建上面的 Release 示例，安装 Python 和 Pillow 即可。下列命令只启动 XGC，短测用于筛选线程数，正式测量另起新进程。每轮反转各配置的先后顺序，首个配置须为 1。重复运行时换一个批名。

```powershell
python -B -X utf8 bench/engines/parallel.py sweep 10000d 50000 100000s 1000000b --threads 1 2 4 8 16 --rounds 1 --warm 12 --frames 36
python -B -X utf8 bench/engines/parallel.py xgc-parallel 1000 10000 20000 30000 40000 50000 60000d 75000s 100000s 100000b 200000b 500000b 1000000b --threads 1 8 16 --rounds 5 --warm 24 --frames 100
python -B -X utf8 bench/engines/parallel.py xgc-limit 75000d --threads 1 8 16 --rounds 5 --warm 24 --frames 100
```

[脚本](engines/parallel.py)逐进程设置 `XGC_THREADS` 并校验程序哈希、设备、定相位 PNG、绘制次数和每帧实际工作的绘制线程数。计数为零表示没有向池派发工作，含单线程、小场景和两档静态场景预热后的缓存命中。输出在 `bench/engines/results/<批名>/`。`samples.jsonl` 保留原始微秒数与参与线程数，`summary.csv` 的 `paired_fps_pct` 先对同一轮的 FPS 求相对单线程的百分比，再跨轮取中位数。使用独立播放器时见[启动方式](../docs/user-guide.md#6-独立游戏与播放器xgc-player)。

### 十万动态物体的帧时

在 `xgc/` 依次构建各版本的 [Release 实窗程序](../crates/xgc-player/examples/grid_bench.rs)，每次将程序复制到本树临时目录并用不同文件名保存。按[同机互斥](../../tools/README.md#同机验证互斥)将构建与正式测量分开。下例的首项是新输出目录，末项是候选程序，中间可以加任意数量的实测版本。

```powershell
cargo +1.95.0 build --locked --release -p xgc-player --example grid_bench
python -B -X utf8 bench/engines/stability.py ../tmp/grid-default ../tmp/start.exe ../tmp/aligned.exe ../tmp/slices.exe
python -B -X utf8 bench/engines/stability.py ../tmp/grid-eight ../tmp/start.exe ../tmp/aligned.exe ../tmp/slices.exe --threads 8 --count 175000
python -B -X utf8 bench/engines/stability.py ../tmp/grid-transition ../tmp/p99/slices.exe ../tmp/horizon/surface.exe --static-frames 1000
```

[采集脚本](engines/stability.py)按 10 万动态、5 万动态、10 万静态依次采样。动态档逐个更新所有实体的位置，走正常层级、游戏相机与实窗提交。各版本五轮独立进程，每轮倒转先后顺序，预热 24 帧后测 100 帧。候选最后另起进程测 6,000 帧。每次检查设备、程序、实际线程数、绘制次数、定相位图像覆盖量与 PNG 摘要。保留 `samples.jsonl` 的全部帧时，计时范围同[三引擎实窗负载](#三引擎实窗负载对照)。

`--static-frames 1000` 只把每轮末尾的静态段延长到 1,000 帧，动态短测与长测不变。静态段预热后采样，不能据此判断切换动作本身的耗时。逐轮用候选帧时分位数除以同轮基线，再取五个相对差的中位数。

省略 `--threads` 会从子进程环境移除 `XGC_THREADS` 并核对播放器实际报告 1 线程。`--count` 指定目标动态数量，默认 10 万。不同于对照档的目标放在最前，长测只跑目标档。目标档每轮及长测分别要求平均吞吐 ≥ 60 FPS，最近秩 P99 ≤ 1/60 秒。直接对整数微秒做乘法判定，另报 P95、最慢帧、超过 1/60 秒的帧数和比例。上两轮的历史样本按采集时的 P95 标准复算。上屏延迟、带阴影场景和带动画角色各自验收。基色纹理另用 `cargo +1.95.0 test --locked --release -p xgc-render --lib texture_bind::tests -- --nocapture --test-threads=1` 读回像素。独占时运行 `cargo +1.95.0 test --locked --release -p xgc-render --lib measure_mip_upload -- --ignored --nocapture` 测生成多级纹理的额外开销。

最近一次复建用 `6e597b4`、`59b5397`、`4fff878`、`3bda0d3` 分别对应 `start`、`ordered`、`aligned`、`slices`。使用本版采集脚本，先跑前三版，再用上方命令对比最终版。实测与混合实窗对照见[决策记录](../../Docs/决策记录.md#动态物体慢帧与实窗级联阴影)。

父进程每隔约一秒记录 `cpu_intervals`，每项依次是自监测开始的毫秒数、系统总时间增量、空闲时间增量和受测进程 CPU 时间增量。后三者单位均为 100 ns。每段其他 CPU 占比为 `100 × (总量 − 空闲 − 受测进程) / 总量`。监测覆盖启动、预热和回读，最后不足一秒的部分只计入进程全程占比 `other_pct`。分段数据用于定位负载波动，不按段删帧。

### 多模型实时阴影实窗

上面的同一份实窗示例另设模式 3。[采集脚本](engines/window_shadows.py)在 1280×720 窗口交错放置 128×72 个独立实体，方块、圆柱、球体与八套基色、金属度和粗糙度组合，另有一面接影墙。每帧逐实体写位置和旋转，平移相机，执行层级传播和游戏绘制。断言 9,217 个绘制项、3 次主绘制、4 级实时方向光共 12 次阴影绘制，主视图和阴影均未剔除。实窗间隔与前面的网格口径一致，计时使用每级 1024² 阴影。

在 `xgc/` 构建并分别保存使用相同夹具的程序。按顺序允许一次画质变化，变化前各版的所有回读须与基线一致，变化后各版须与最终版一致。按[同机互斥](../../tools/README.md#同机验证互斥)独占运行，首项为新目录，末项为最终版。只有基线时可先采集五轮。各进程显式指定 8 线程，预热 24 帧后测 100 帧，逐轮反转程序顺序。

```powershell
python -B -X utf8 bench/engines/window_shadows.py ../tmp/shadow-window ../tmp/start.exe ../tmp/aligned.exe ../tmp/slices.exe
```

每轮计时结束后另取连续四帧，分别回读无阴影、512²、1024² 和 4096²。要求同版重复、跨版无影及单独性能改动前后的画面逐字节一致。以基线同相位 4096² 为公共参照，对 512² 和 1024² 各自统计四帧全图 RGB 绝对差、平方差，以及三组相邻帧的有符号误差变化绝对值。三项总和都要分别下降。每项除以参与的帧数或帧对数和 1280×720×3 得均值。这个指标包含运动轮廓与阴影变化，不能直接推算人眼可见的闪烁。原始回读留本地，归档程序与图像摘要、误差整数和及原始帧时。

### 作者表面函数实窗

沿用上面四级阴影夹具，`--count 16128` 改成 168 × 96 个动态物体和一面接影墙，仍要求全部可见、3 次主绘制和 12 次阴影绘制。只在实窗示例显式传入作者文件。`--surface` 对末项程序生效，先读文件再单独计时同步验证和安装管线，重复提交同一源码须命中，再按原来规则预热和计时。每轮保存源码 SHA-256、安装微秒和实际帧数据。

在 `xgc/` 构建，保留本树基线 `slices.exe` 与本次程序 `surface.exe`。以下采集命令需在[独占区间](../../tools/README.md#同机验证互斥)运行，输出目录须不存在。只运行雨湿示例时无需基线程序。读回 `16128-3.png` 看计时配置的相位 0，另有 16 张 RGBA 原始图。

```powershell
cargo +1.95.0 build --locked --release -p xgc-player --example grid_bench
Copy-Item -LiteralPath target/release/examples/grid_bench.exe -Destination ../tmp/surface.exe
python -B -X utf8 bench/engines/window_shadows.py ../tmp/rain ../tmp/surface.exe --count 16128 --identical --surface crates/xgc-render/examples/rain.wgsl
python -B -X utf8 bench/engines/window_shadows.py ../tmp/builtin ../tmp/slices.exe ../tmp/surface.exe --count 16128 --identical --rounds 20
python -B -X utf8 bench/engines/window_shadows.py ../tmp/identity ../tmp/slices.exe ../tmp/surface.exe --count 16128 --identical --rounds 20 --surface crates/xgc-render/src/surface_default.wgsl
python -B -X utf8 bench/engines/surface_report.py ../tmp/builtin/samples.jsonl ../tmp/identity/samples.jsonl ../tmp/rain/samples.jsonl
```

`--identical` 要求同轮次所有程序和各自重复运行的 16 张图一致。雨湿示例单测，不与恒等表面强求相等。[复算](engines/surface_report.py)按每轮两份程序的相对变化取中位，固定种子 5752，按整对有放回抽取 10,000 次，报告百分位区间。这个区间描述本机采集波动，不能消除背景负载偏差。统计安装时间不包含文件读取、下一帧等待或上屏延迟。

### 项目材质实窗

复现三球场景可在仓库根执行下面的命令。按[同机互斥](../../tools/README.md#同机验证互斥)选择 Window 模式，并将临时目录与用户数据指向本树。输出目录必须不存在。生成的 `SurfaceStudy` 可直接由播放器打开或用于导出。

```powershell
$env:RUST_TEST_THREADS = '1'
$previousCapture = $env:XGC_PROJECT_SHADER_CAPTURE
$env:XGC_PROJECT_SHADER_CAPTURE = "$PWD\tmp\study"
try {
    cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-cli --test project_shader -- --nocapture
} finally {
    $env:XGC_PROJECT_SHADER_CAPTURE = $previousCapture
}
```

在 `xgc/` 按[同机互斥](../../tools/README.md#同机验证互斥)执行。用上节 Release 构建方式保留旧版 `ordered.exe` 和当前版 `tuned.exe`。首版 `bound.exe` 是优化逐帧材质查找前保留的二进制，历史结果可直接用 `surface_report.py` 从原始记录复算。重新对照时，最后两份程序都要支持项目材质。

```powershell
$kit = 'crates/xgc-render/examples/materials'
Copy-Item -LiteralPath $kit -Destination ../tmp/neutral -Recurse
foreach ($stem in 'Wet','Rock') {
    Copy-Item -LiteralPath crates/xgc-render/src/surface_default.wgsl -Destination "../tmp/neutral/Shaders/$stem.wgsl"
}
python -B -X utf8 bench/engines/window_shadows.py ../tmp/default ../tmp/ordered.exe ../tmp/tuned.exe --count 16128 --identical --rounds 20
python -B -X utf8 bench/engines/window_shadows.py ../tmp/inert ../tmp/ordered.exe ../tmp/tuned.exe --count 16128 --identical --rounds 20 --surface ../tmp/neutral
python -B -X utf8 bench/engines/window_shadows.py ../tmp/mixed ../tmp/bound.exe ../tmp/tuned.exe --count 16128 --identical --rounds 20 --surface $kit --surface-all
python -B -X utf8 bench/engines/window_shadows.py ../tmp/long ../tmp/tuned.exe --count 16128 --identical --long --surface $kit
python -B -X utf8 bench/engines/surface_report.py (Get-ChildItem bench/evidence/project-*.jsonl).FullName
foreach ($case in 'default','mixed') {
    python -B -X utf8 bench/engines/surface_report.py --combine "bench/evidence/project-tuned-$case.jsonl" "bench/evidence/project-repeat-$case.jsonl"
}
```

目录模式用 [Wet.mat 和 Rock.mat](../crates/xgc-render/examples/materials) 两份材质，八组实体依次选择内置、湿润和岩石表面，保留每组基色和金属度、粗糙度覆盖。默认只给最后一份程序传目录。恒等对照保持输出一致，`--surface-all` 则让两版读取同一套真实材质。记录整个目录摘要。安装计时从读取两份材质开始，包括读取源码、校验和同步创建管线，不含建立资产目录索引或首帧。实窗前检查重复预热不重编。

### 项目 PBR 贴图实窗

从上节三球测试导出[海岸样板](../crates/xgc-render/examples/coast)时，在进程环境设置 `XGC_PROJECT_MAP_CAPTURE` 指向新的绝对目录。需要和无贴图版本对照时，另将 `XGC_PROJECT_SHADER_CAPTURE` 指向不同的新目录。将 `XGC_PROJECT_HELPER_CAPTURE` 另指向新目录，会保留两份 WGSL 各自定义 `shade` 的同画面工程。测试逐字节比对这两份海岸样板的原生、目录包和单文件包图像。所有输出目录的父级必须存在，并和测试临时目录同卷。关闭测试进程后恢复环境。用 `xgc export-game` 导出其中的 `SurfaceStudy`，用同次构建的 `xgc-player` 回放原始目录和导出包。参考[材质贴图契约](../docs/modules/渲染管线.md#项目-pbr-贴图)。

在 `xgc/` 执行实窗测量，保留 `11783ed` 的基准程序 `tuned.exe` 和本轮 `mapped.exe`。先遵守[同机互斥](../../tools/README.md#同机验证互斥)，选择 Measure。每组使用新目录。前两组比较内置与既有 WGSL 的开销，第三组仅在新版启用三张[中性贴图](../crates/xgc-render/examples/neutral)。三组均要求跨版本的 16 张图逐字节相同。真实材质单独计时，要求同规模短测和长测图像相同。

```powershell
$kit = 'crates/xgc-render/examples'
python -B -X utf8 bench/engines/window_shadows.py ../tmp/maps-builtin ../tmp/tuned.exe ../tmp/mapped.exe --count 16128 --identical --rounds 20
python -B -X utf8 bench/engines/window_shadows.py ../tmp/maps-surface ../tmp/tuned.exe ../tmp/mapped.exe --count 16128 --identical --rounds 20 --surface "$kit/materials" --surface-all
python -B -X utf8 bench/engines/window_shadows.py ../tmp/maps-neutral ../tmp/tuned.exe ../tmp/mapped.exe --count 16128 --identical --rounds 20 --surface "$kit/neutral"
python -B -X utf8 bench/engines/window_shadows.py ../tmp/maps-coast ../tmp/mapped.exe --count 16128 --identical --rounds 20 --surface "$kit/coast"
python -B -X utf8 bench/engines/window_shadows.py ../tmp/maps-long ../tmp/mapped.exe --count 16128 --identical --long --surface "$kit/coast"
python -B -X utf8 bench/engines/window_shadows.py ../tmp/maps-stress ../tmp/mapped.exe --count 20736 --identical --rounds 5 --surface "$kit/coast"
python -B -X utf8 bench/engines/window_shadows.py ../tmp/maps-stress-long ../tmp/mapped.exe --count 20736 --identical --long --surface "$kit/coast"
python -B -X utf8 bench/engines/surface_report.py (Get-ChildItem bench/evidence/maps-*.jsonl).FullName
```

`map_bytes` 为每层各级像素数乘以 RGBA8 的四个字节。共用层只算一次。`compile_us` 到同步预热返回为止，包括文件、解码和发出 GPU 工作。`ready_us` 从同一起点到显式提交并等待设备完成。两者不能相加，均不计入稳态采样，也不能当作 GPU 着色时间。PNG 依原始字节求摘要，文本与 WGSL 各自按 Git 检出行尾复核。

### 海岸材质的预热与热重载

在 `xgc/` 分别从 `6a80c50` 和当前实现执行 `cargo build --offline --locked --release -p xgc-render --example surface_updates`。另存为 `../tmp/full.exe` 和 `../tmp/stream.exe`。用独占 Measure 运行，目录及输出文件必须尚未创建。新程序在两种路径使用同一个二进制。独立同步参考最后运行，供图像复核，不能和之前的编译时间直接比较。

```powershell
$trial = '../tmp/hot'
New-Item -ItemType Directory $trial
python -B -X utf8 bench/engines/surface_updates.py "$trial/stream.jsonl" --work $trial --binaries ../tmp/full.exe ../tmp/stream.exe --background
../tmp/stream.exe prepare "$trial/coast" 256
foreach ($mode in @('stress','reference')) {
    ../tmp/stream.exe $mode "$trial/coast" 256 "$trial/$mode" 100 > "$trial/$mode.jsonl"
    if ($LASTEXITCODE) { throw $mode }
}
python -B -X utf8 bench/engines/surface_updates.py "$trial/stream.jsonl" --stress $trial
```

从[原始证据](evidence/material-updates/stream.jsonl)复算时使用最后一条命令，将 `$trial` 设成 `bench/evidence/material-updates`。十轮内奇数轮先全量、再增量、再后台，偶数轮反序。每个进程预热一次，再分别往返修改 UV、基色和源码各两次。每轮取四次修改的中位数，按进程配对，用 10,000 次自助抽样估计中位变化的 95% 区间。首帧 P95 使用所有修改的最近秩。256² 用项目原图，1024² 按行列平铺四次，考察相同内容在更大贴图下的解码和上传成本。

`host_us` 为调用线程累计耗时，后台只含请求与轮询。计时从写盘结束后的请求开始，`ready_us` 到发布、提交并等待设备完成，`visible_us` 再包含绘制并读回 256 × 128 首帧。后台等待时验证上一帧，`waiting_frames` 和 `waiting_max_us` 记录读回次数与最慢耗时。上述耗时均非 GPU 时间戳，也不含显示器呈现。每次压力测试的有效源码连续提交两遍，仅后一次可发布。分项只统计最终候选，总耗时计入被取代的请求。详见[测量和限制](../../Docs/决策记录.md#项目材质的后台准备和局部替换)。

下列稳态复核使用 `ac1afed` 与 `64df665` 的 `grid_bench` Release 程序，均在计时前主动预热同一组海岸材质。长测另起进程。仍需独占 Measure、全帧采样和逐相位画面核对。

```powershell
$kit = 'crates/xgc-render/examples/coast'
python -B -X utf8 bench/engines/window_shadows.py ../tmp/updates-window ../tmp/mapped.exe ../tmp/streamed.exe --count 16128 --identical --rounds 20 --surface $kit --surface-all
foreach ($name in @('updates-heavy','updates-heavy-b','updates-heavy-c','updates-heavy-d')) {
    python -B -X utf8 bench/engines/window_shadows.py "../tmp/$name" ../tmp/mapped.exe ../tmp/streamed.exe --count 20736 --identical --rounds 5 --surface $kit --surface-all
    if ($LASTEXITCODE) { throw $name }
}
python -B -X utf8 bench/engines/window_shadows.py ../tmp/updates-long ../tmp/streamed.exe --count 20736 --identical --long --surface $kit
python -B -X utf8 bench/engines/surface_report.py (Get-ChildItem bench/evidence/updates-*.jsonl).FullName
python -B -X utf8 bench/engines/surface_report.py (Get-ChildItem bench/evidence/updates-heavy*.jsonl).FullName --combine
```

### 分段实窗与旋转阴影

在 `xgc/` 用上节 Release 命令分别保存 `surface.exe`、`band.exe`、`streams.exe`、`resident.exe`。这些是不同提交的程序名，不能复制同一程序充当多组。采集遵守[同机互斥](../../tools/README.md#同机验证互斥)，实窗性能选 Measure，GPU 图像选 Window，隔离本树临时目录。下面的输出目录必须尚不存在。

```powershell
python -B -X utf8 bench/engines/stability.py ../tmp/pairs ../tmp/surface.exe ../tmp/streams.exe --threads 8 --count 200000 --static-frames 1000
python -B -X utf8 bench/engines/stability.py ../tmp/limit ../tmp/surface.exe ../tmp/resident.exe --threads 8 --count 300000 --static-frames 1000
python -B -X utf8 bench/engines/frame_phases.py ../tmp/trace ../tmp/resident.exe
python -B -X utf8 bench/engines/window_shadows.py ../tmp/filter ../tmp/surface.exe ../tmp/band.exe ../tmp/streams.exe --count 16128
python -B -X utf8 bench/engines/window_shadows.py ../tmp/cache ../tmp/streams.exe ../tmp/resident.exe --count 16128 --identical --rounds 20
python -B -X utf8 bench/engines/window_shadows.py ../tmp/large ../tmp/streams.exe ../tmp/resident.exe --count 20736 --identical
python -B -X utf8 bench/engines/window_shadows.py ../tmp/rain ../tmp/resident.exe --count 20736 --identical --surface crates/xgc-render/examples/rain.wgsl
python -B -X utf8 bench/engines/surface_report.py ../tmp/cache/samples.jsonl ../tmp/large/samples.jsonl ../tmp/rain/samples.jsonl
```

复测 10 万时省略 `--count` 和 `--threads`。17.5 万和 20 万分别指定 `--count 175000` 和 `--count 200000`，均保留 `--threads 8`。逐轮交替正序和反序，只有末项程序跑 6,000 帧长测。阴影 20,736 档为 192 × 108 个运动体，另有接影面。单程序的 `--identical` 仅核对重复运行的一致性。雨湿示例的像素变化与内置程序另比。

用顺序索引版 `ordered.exe` 复测时，20 万同轮保留原版和驻留版。其余三档与驻留版直接比较，10 万、17.5 万、30 万分别使用独立目录。以同一轮的驻留版为分母，计算各分位数的相对变化，再取五轮中位数。静态计时的前两段另按每 100 帧取第 95 小值。

```powershell
python -B -X utf8 bench/engines/stability.py ../tmp/order20 ../tmp/surface.exe ../tmp/resident.exe ../tmp/ordered.exe --threads 8 --count 200000 --static-frames 1000
python -B -X utf8 bench/engines/stability.py ../tmp/order30 ../tmp/resident.exe ../tmp/ordered.exe --threads 8 --count 300000 --static-frames 1000
python -B -X utf8 bench/engines/frame_phases.py ../tmp/traceorder ../tmp/ordered.exe
python -B -X utf8 bench/engines/window_shadows.py ../tmp/orderlarge ../tmp/resident.exe ../tmp/ordered.exe --count 20736 --identical
python -B -X utf8 bench/engines/window_shadows.py ../tmp/orderrain ../tmp/ordered.exe --count 20736 --identical --surface crates/xgc-render/examples/rain.wgsl
python -B -X utf8 bench/engines/window_shadows.py ../tmp/longlarge ../tmp/ordered.exe --count 20736 --identical --long
python -B -X utf8 bench/engines/window_shadows.py ../tmp/longrain ../tmp/ordered.exe --count 20736 --identical --long --surface crates/xgc-render/examples/rain.wgsl
```

阴影的 `--long` 只跑一份程序的一个新进程，预热 24 帧后测满 6,000 帧。不与 `--rounds` 混用，不替代短测。内置和作者表面分别核对各自短测与长测的全部 16 个相位及分辨率组合。复算帧率和超时用上节的 `surface_report.py`，原始记录中的 `passed` 判定同时检查平均帧率和 P99。

长测另列 P99.9（排序后第 5,994 个值）、最长连续超时帧数、60 个不重叠百帧区间内有超时及 P99 超预算的区间数。连续超时可以跨区间。区间属于同一次进程，不能充当独立采样。

```powershell
python -B -X utf8 bench/engines/surface_report.py ../tmp/longlarge/samples.jsonl ../tmp/longrain/samples.jsonl
```

[分段采集](engines/frame_phases.py)单独在子进程中启用 `XGC_GRID_TRACE`。每个场景包含首帧、其余预热帧和计时帧。按帧序号保存各阶段持续时间（ns），整帧和更新仍取原始 CSV（μs）。表格前三列记录物体写入、层级和取交换链图。实际取图位置见[延后获取窗口图像](#延后获取窗口图像)。单模型动态另有行映射、刚体写回和空间分组。其余列依次为绘制列表收尾、可见性、阴影准备及提交、主绘制准备、分组及上传、主通道编码与提交、后处理与帧末整理、呈现和事件泵。首帧从开始写入到泵完事件，另列世界构造耗时。常规整帧仍量到下一帧开始。这些区间包含驱动、队列与调度等待，GPU 通道时间戳须另外采集。每帧分段总和不能超过原始帧时的取整上界。

[旋转回归](../crates/xgc-render/tests/shadow_sweep.rs)用同一掠射光和地面，25 帧内绕 Y 轴从 −0.16 转到 0.16 弧度、同时前移 1.5 单位，近远面为 1 和 6。观察 24 根柱子的投影跨过级联边界。运行以下测试时为两版分别指定 `before`、`after` 输出路径。未设置环境变量时仅执行断言。

```powershell
$env:XGC_SHADOW_SWEEP = "$PWD/../tmp/before"
cargo +1.95.0 test --locked -p xgc-render --test shadow_sweep
Remove-Item Env:XGC_SHADOW_SWEEP
python -B -X utf8 bench/engines/shadow_sweep.py ../tmp/before ../tmp/after ../tmp/sweep.jsonl
```

[图像复算](engines/shadow_sweep.py)记录设备、每张 RGBA 摘要、RGB 绝对差和平方差的整数和、帧间有符号残差变化的绝对值和。先核对无影图一致，再分别固定两版的 2048² 图为共同参照，比较 512² 和 1024²。归一化按 320 × 180 × 3 乘 25 帧或 24 个帧对。该指标没有按运动矢量重投影，不能代替开放世界的时域验收。

### 多模型运动与阴影

[混合负载](../crates/xgc-render/tests/mixed_motion.rs)在 1280×720 离屏目标上交错排列 880 个独立平移和转动的方块、圆柱、球体，四组基色、金属度和粗糙度交叉组合，另有接影墙。移动相机、实时方向光、四级 512² 阴影，预热 24 帧再测 100 帧。墙钟包含写全局变换、提交和逐帧等待 GPU，时间戳分别记录主绘制及四次阴影。此处不包含层级传播、交换链与上屏。

在 `xgc/` 各版本执行构建命令，将输出的测试程序分别复制到本树临时目录。独占时用 [mixed.py](engines/mixed.py) 交替运行，默认五轮。复查慢帧时可加 `--rounds 20`，让两个执行顺序各占十轮。第一份提供参照，允许追加多份应保持像素不变的性能版本，最后一份验证阴影画质和合批。每份程序都要包含同一测试夹具。

```powershell
cargo +1.95.0 test --locked --release -p xgc-render --test mixed_motion --no-run
python -B -X utf8 bench/engines/mixed.py ../tmp/mixed ../tmp/mixBase.exe ../tmp/mixstream.exe ../tmp/mixbatch.exe ../tmp/mixhead.exe
```

计时后另取相位 0、17、53 的无阴影图和 512²、1024²、4096² 阴影图。逐版本复核各轮 RGBA 摘要，无阴影图跨版本一致。每个相位的 512²、1024² 与同一相位的基线 4096² 对照，全图 RGB 绝对误差和平方误差都要下降。原始 `.rgba` 留在本地，`samples.jsonl` 保留程序和画面摘要、各相位误差和原始计时。

### 独立物体的层级与实窗

在 `xgc/` 按[同机互斥](../../tools/README.md#同机验证互斥)先构建，再独占采集。以下是单版本复跑入口。两版比较时从各自的 Release 构建保留独立程序，使用相同探针与输入，按[测量与判定](../acceptance/README.md#测量与判定)交替五对。每轮另启进程，偶数轮先跑候选。不要用测试过程中重新编译的程序替换原件。

```powershell
cargo +1.95.0 test --locked --release -p xgc-sim --test hierarchy_grid --test m0_bench --no-run
cargo +1.95.0 build --locked --release -p xgc-player --example grid_bench
cargo +1.95.0 test --locked --release -p xgc-sim --test hierarchy_grid --test m0_bench -- --ignored --nocapture --test-threads=1
python -B -X utf8 bench/engines/parallel.py roots 100000s 50000d 100000b --threads 1 8 --rounds 5 --warm 24 --frames 100
python -B -X utf8 bench/engines/parallel.py roots-limit 1000000s 1200000s 1398101s --threads 1 8 --rounds 5 --warm 24 --frames 100
```

- [层级探针](../crates/xgc-sim/tests/hierarchy_grid.rs)每档预热 24 步、采 100 步。十万独立网格仅动相机，五万动态网格每步改所有物体及相机的位置。只计 `HierarchySystem::run`，计时外逐行核对位置、修订号增量与末态哈希。稳态要求零分配，网格原型版本变化次数应分别为 0 和 100。保留[十万节点深树](../crates/xgc-sim/tests/m0_bench.rs)作配对回归。
- [实窗网格](../crates/xgc-player/examples/grid_bench.rs)沿用上面的三种运动规则。独立静态每帧执行层级系统，批量静态预热后只改相机全局值。单线程十万独立静态的本机目标为五轮 P95 中位数不超过 1000/60 ms。加档单列每轮达标数，保持画面、绘制与可见实例校验。显式 `s` 档可测至 1,398,101 个物体，`d` 和无后缀的混合档仍限 80 万。独显型号、驱动和负载见[独立物体实测](../../Docs/决策记录.md#独立物体的变换传播)。此目标独立于 S1 静态城的光照和阴影预算。

## 百公里处的固定步与时间稳定性

从 `xgc/` 执行。按[同机验证互斥](../../tools/README.md#同机验证互斥)先编译，计时独占机器，图像回读单独串行。每个版本分别在独立候选树运行 `cargo build --locked --release -p xgc-sim --example origin_route`，保留不同名称的可执行文件。绝对坐标、首次换原点、静止跳步、层级复用和补齐边界行为的对应提交见[决策记录](../../Docs/决策记录.md#百公里处的跨区固定步与时间稳定性)。

```powershell
python -B -X utf8 bench/engines/origin_route.py bench/evidence/origin-route.jsonl
python -B -X utf8 bench/engines/origin_route.py bench/evidence/origin-shifted.jsonl
python -B -X utf8 bench/engines/origin_route.py bench/evidence/origin-tracked.jsonl
python -B -X utf8 bench/engines/origin_route.py bench/evidence/origin-verified.jsonl
cargo test --locked -p xgc-render --test shadows moving_origin_preserves -- --nocapture
```

- 新采集用未存在的文件名代替证据路径，追加 `--binaries <旧程序> <新程序>`。首次换原点不加选项，第二对加 `--optimized`，第三对加 `--hierarchy`，补齐坡面与孤立节点后加 `--verified`。至少五对进程，顺序逐轮反转，记录程序摘要。路线每步写入一个根的位置，推进模拟并向下发射一条射线。换区步统计包含原点提交。程序内部记录纳秒，报告换算为微秒，各轮最近秩 P99 取中位数，最慢步取全批最大。
- [阴影运动序列](../crates/xgc-render/tests/shadows.rs)用独立的两套视图和 TAA 历史渲染相同的俯视运动。一套固定原点，另一套在第 16 帧同时改变 XZ 单元，帧编号从 0 起。输出 `ORIGIN` 后的 JSON 记录每帧两个 RGBA 摘要、RGB 绝对差总量、峰值和相邻帧有符号差值变化的绝对值总量。两项总量分别除以 256 × 144 × 3，32 帧各自最大值均须小于 0.05，单通道差的全序列峰值不超过 16。没有 GPU 时跳过不能算通过。用 `python -B -X utf8 bench/engines/test_grid.py` 校验[逐帧证据](evidence/origin-motion.jsonl)与各组交替采样。

## 原生分区的装卸与回访

在 Windows 的 `xgc/` 目录运行。按[同机互斥](../../tools/README.md#同机验证互斥)用 Cpu 构建，Measure 独占采样。四个版本分别在独立候选树执行 `cargo build --locked --release -p xgc-host --example cell_route --features window-input,window-audio`。将 `target/release/examples/cell_route.exe` 分别留为 `direct.exe`、`prefetch.exe`、`reuse.exe`、`packed.exe`。版本和实测见[决策记录](../../Docs/决策记录.md#原生分区的装卸与回访)。

在同一工作目录使用新路径。先用 `reuse.exe <目录> make` 一次性生成[原生分区](../crates/xgc-host/examples/cell_route/fixture.rs)。数据目录必须尚不存在。采集命令为 `python -B -X utf8 bench/engines/cell_route.py <新文件> --binaries <旧程序> <新程序> --map <目录>`。按下表顺序配对，第二组追加 `--paced`。已有证据可直接从 `xgc/` 复核。

| 对照 | 复核命令 |
|---|---|
| 同步读盘和首版预取 | `python -B -X utf8 bench/engines/cell_route.py bench/evidence/cells-first.jsonl` |
| 首版预取和减少扫描、复用临时数组的版本，含节拍试验 | `python -B -X utf8 bench/engines/cell_route.py bench/evidence/cells-reuse.jsonl` |
| 同步读盘和复用临时数组 | `python -B -X utf8 bench/engines/cell_route.py bench/evidence/cells-direct.jsonl` |
| 复用临时数组和整列装配，采集时追加 `--paired-paced` | `python -B -X utf8 bench/engines/cell_route.py bench/evidence/cells-packed.jsonl` |
| 同步读盘和整列装配 | `python -B -X utf8 bench/engines/cell_route.py bench/evidence/cells-columns.jsonl` |

完整节拍路线沿用整列装配的实现，在同一个样例增加 `drive` 模式。用当前树重新构建样例，保留为 `drive.exe`。复核用 `python -B -X utf8 bench/engines/cell_route.py bench/evidence/cells-drive.json --baseline bench/evidence/cells-columns.jsonl`。新采集时把第一个路径换成不存在的文件，追加 `--drive <程序> --map <目录>`。一次行进 166.4 秒，按相同索引、逐步命中和最终状态校验。单次长路线只用于检查时序和尖峰，性能变化仍以五对试验判定。

[采集器](engines/cell_route.py)记录两个程序和索引的 SHA-256、各区文件长度。每组五对交替，按单调时钟保留纳秒。另起两进程各做八张 320 × 180 的四级方向光阴影读回。第二组仅候选做五轮节拍试验，第四组两端做五对交替，保留前 321 步实际起步时刻，不删超时步。[交叉检查](engines/test_grid.py)核对五组程序、数据、图像和世界状态。

- `frames` 包含边界准备、提交、下一次预取请求或平时轮询、写相机、固定步和射线。身份断言与画面读回在计时外。第零步单报，P50、P95、P99 取最近秩。边界 78 步的 P99 等于最大值。`events` 依次是步号、单元 X、Z、新读文件总字节、准备和提交纳秒。准备包含轮询和可能的等待。预取方案在提交中完成碰撞查询同步，对照则在当次固定步中完成。
- `stream` 记录整个进程的分区计数，包含第零步。队列、读取和解码是各任务时间之和，解码含摘要、反序列化和行装配。`max_ready_ns` 是单任务从派发到装配完毕的最长时间。`late` 为进入边界时尚未就绪的次数，不含第零步。CPU 压力路线不休眠，节拍路线每米按 1/60 秒排期，两者都按已知路线提前请求下一组。
- `peak_sample_bytes` 取每隔约 10 ms 查询 Windows 进程峰值工作集得到的最大值，可能漏掉进程退出前的最后增长。原文件预算只限制未卸载、待提交和在途单元对应的源字节。工作集、分配量和显存需另计。

### 分区提交分项与往返画面

沿用以上构建与目录。版本见[分项与往返实测](../../Docs/决策记录.md#分区提交分项与往返画面)。使用相同场景和着色器的两端做五对交替。采集 `cell_route.py` 时加 `--paired-paced`。另用 `python -B -X utf8 bench/engines/cell_commit.py <新文件> --baseline bench/evidence/cells-columns.jsonl --program <程序> --map <目录>` 单独采集完整 60 Hz 路线，候选连续执行五次，每次用不同路径。每轮 9,985 步，启动时间和进程工作集单独记录。复算已存结果时在 PowerShell 运行以下命令。

```powershell
$files = 1..5 | ForEach-Object { "bench/evidence/cell-batch-drive-$_.json" }
$pairs = 1..4 | ForEach-Object { "bench/evidence/cell-confirm-$_.jsonl" }
python -B -X utf8 bench/engines/cell_commit.py bench/evidence/cell-profile-drive.json --baseline bench/evidence/cells-columns.jsonl
python -B -X utf8 bench/engines/cell_route.py bench/evidence/cells-batch.jsonl
python -B -X utf8 bench/engines/cell_commit.py bench/evidence/cells-batch.jsonl
python -B -X utf8 bench/engines/cell_commit.py bench/evidence/cells-batch.jsonl --series @files
python -B -X utf8 bench/engines/cell_commit.py bench/evidence/cells-batch.jsonl --confirm @pairs
python -B -X utf8 bench/engines/cell_motion.py
```

- `commits` 与 `events` 逐项对应。校验含待装入行平移，平移单列常驻世界，卸载含句柄和组件列移除，追加含装入及临时世界释放。物理同步在求解器锁内计时。提交总时长扣去这五项是宿主整理、锁等待和调用等剩余开销。非跨区轮询见 `polls`。跨区时数组对应位置填零，实际轮询算入准备时间。
- [五轮复核](engines/cell_commit.py)以两端配对文件中候选程序的 SHA-256、数据索引和最终世界为准，逐轮检查 78 个边界、预取与资源计数。起步序列不得重复。报告分开列出提交超过 1 ms 的步号和超过下一步期限的步号，后者附起步偏移和执行时长，单位微秒。无休眠压力与 321 步短路线的比较用配对差幅中位数及 10,000 次整对重采样区间。
- 画面采集使用 Window 互斥。在 PowerShell 7 中运行 `& <程序> <目录> motion > <新文件>`。每帧在同一世界位置渲染两遍，分别常驻两个邻域的并集与实际换区。逐帧校验路面身份和距离、四级方向光阴影、绘制次数、TAA 历史与图像摘要。`total` 为两图 RGB 逐通道绝对差的总和，`motion` 为相邻帧两图有符号差值之差的绝对值总和，`peak` 是单通道最大差。前两项除以 172,800 得每通道平均码值。离屏读回不计入性能对照。

独立确认另用 `cell_route.py` 采四组，不加节拍选项。按旧新、新旧、旧新、新旧安排各组的 `--binaries`，共 20 对，不并入最初五对。每个进程保留全部时间和工作量。确认脚本核对程序顺序、相同索引、状态和画面，拒绝重复的时间序列。输出分项 P50 和提交、跨区步、普通步、全步的 P99 均为微秒，整程累计用毫秒，进程峰值用 MiB。

在 Window 互斥下用 `cargo test --locked -p xgc-cli --test project_shader -- --nocapture` 核对原生场景、目录包、单文件包的真实像素。再用 `cargo test --locked -p xgc-render --test project_shader` 验证项目 WGSL 在极值单元的周期坐标与热更新。两者都需可用的 GPU。

独占回归在 Measure 内设置 `RUST_TEST_THREADS=1`，运行 `cargo test --locked --release -p xgc-host -p xgc-sim --features xgc-host/window-input,xgc-host/window-audio --test scene_idle --test hierarchy_grid -- --ignored --nocapture`。层级复测使用同次编译得到的 `hierarchy_grid` 可执行文件，参数为 `--ignored --nocapture --test-threads=1`，连续启动十次。校验二进制摘要与每轮世界哈希，按每轮 100 个值中的第 99 小值统计。

### 一万条休眠进度与跨区移动

[实测与取舍](../../Docs/决策记录.md#一万条休眠进度与跨区移动) · [原生行驶与回访](../crates/xgc-host/examples/cell_route/history.rs) · [原始数据](evidence/cell-history/) · [复算和采集](engines/cell_history.py)

在 `xgc/` 运行。已存记录可直接复算。第一组只改进度更新与查找，第二组还复用本步已核对的常驻名单。两组各自和同一份旧程序配对。

```powershell
python -B -X utf8 bench/engines/cell_history.py bench/evidence/cell-history
python -B -X utf8 bench/engines/cell_history.py bench/evidence/cell-history/departures --baseline bench/evidence/cell-history/baseline.jsonl
python -B -X utf8 bench/engines/test_grid.py GridTests.test_cell_history_trials
```

重采时在隔离工作树中用 `c4bcc13` 的运行库和本批 `xgc-host/examples/cell_route.rs`、`cell_route/` 下的样例构建对照。候选使用本批运行库和相同样例。用 `cargo build --locked --release -p xgc-host --features window-input,window-audio --example cell_route`，分别保留两份程序。执行一次 `<旧程序> <尚不存在的原生目录> make`，之后两份程序都读这个目录。测量、普通回归与窗口复核按[同机互斥](../../tools/README.md#同机验证互斥)分开。

| 次序 | 在 `python -B -X utf8 bench/engines/cell_history.py <新建的空结果目录>` 后追加参数 | 记录 |
|---|---|---|
| 改动前 | `--root <原生目录> --before <旧程序>` | 保留 0、1、10,000 条各两轮，后半反向 |
| 改动后 | `--root <原生目录> --programs <旧程序> <候选> --mode forward`，重复一次把模式改为 `reverse` | 两组各五对，交换程序先后和场景先后。无变更旧路线及带移动网格的 0、1、10,000 条分别比较 |
| 单项复测 | 同上改为 `--mode empty` 或 `--mode single` | 单独测 0 条或 1 条，各 20 对 |
| 节拍复核 | 同上改为 `--mode drive` 和 `--mode reference` | 候选、旧程序各一次 10,000 条，各 166.4 秒，逐步检查实际起步时刻、跨界等待和错过的截止时间 |
| 画面 | 同上改为 `--mode images` | 两程序各读 0、10,000 条各八帧，离屏 320×180、三种模型、四级方向光阴影。按帧核对 RGBA 摘要和绘制数，屏蔽回读计时 |

- 无变更用原山路。带移动网格时在原生目录末端按逆序选取非路面实体，每四个删除一个，其余抬高 0.5 m。起步前已实际装入并修改，最后一个被修改分区随第零步换出。每步在 X 轴移动 1 m，192～1856 m 之间往返三次。物体在提交前更新位置，沿途同一持久 ID、同一句柄。每步推进模拟、向下查路面，换区后清点实体。最终回访全部改动并比较有序分区快照。该快照只包含已发布的分区进度。
- `stream` 包括布置和第零步，不含计时后逐区回访。`events` 只含路线上的 79 组，首装与 78 次切换分开。提交包含宿主、世界交换和物理刷新。宿主时间按同次提交减去五个内部分项计算。`frames` 还包含移动、等待、预取、模拟和射线。整步 P99 取第零步之后 9,984 步的最近秩。每轮切换 P99 等于该轮最慢的提交。无休眠的压力测量考察排队和阻塞，60 Hz 单次检查实际截止时间。
- 总结按轮报中位与范围，配对差用每对相对变化的中位数和 10,000 次有放回抽样的 95% 区间。计时进程与画面进程分开，所有时间原值为纳秒。Windows 峰值为进程工作集采样，包含布置与回访。完整存读档另见下节。

### 分区返程与预取

[结论和限制](../../Docs/决策记录.md#分区返程与预取) · [原始记录](evidence/cell-return/) · [分项校验](engines/cell_return.py) · [行驶程序](../crates/xgc-host/examples/cell_route.rs)

在 `xgc/` 执行。第一条命令逐组复算现有记录。第二条还检查改坏切换步号、耗时与读回摘要的反例。

```powershell
python -B -X utf8 bench/engines/cell_return.py bench/evidence/cell-return
python -B -X utf8 bench/engines/test_grid.py GridTests.test_cell_return_trials
```

重采在各自的独立工作树执行 `cargo build --locked --release -p xgc-host --features window-input,window-audio --example cell_route`。计时对照为 `0807410`，候选为 `3c02436`，两者使用完全相同的行驶程序。最后一组折返画面用本节所在提交另编译，加了采样点，不参与计时。三份程序都在同一台机器使用同一原生目录，生成方式见[上一节](#一万条休眠进度与跨区移动)。为新结果建空目录，例如 `bench/evidence/return-local/`，与 `cell-history/` 同级。命令用占位名表示本地路径。按[互斥要求](../../tools/README.md#同机验证互斥)分开运行。

| 次序 | 在 `python -B -X utf8 bench/engines/` 后接以下脚本和参数 | 统计单位 |
|---|---|---|
| 诊断 | `cell_return.py <结果> --root <原生目录> --before <旧程序>` | 无节拍一万条一次，再测 60 Hz 折返零条一次、一万条两次 |
| 短折返 | `cell_history.py <结果> --root <原生目录> --programs <旧程序> <候选> --mode return` | 一万条，交替先后五对，再将模式改为 `return-reverse` 反序五对，每进程 513 步 |
| 连续压力 | 同上分别改用 `forward` 和 `reverse` | 四档，每档十对，整轮 9,985 步。零、一和一万条记录另用 `empty`、`single`、`many` 各追加二十对 |
| 60 Hz 长线 | 同上分别改用 `reference` 和 `drive` | 一万条，两版各一轮 166.4 秒 |
| 独立读回 | 同上用 `images`，另跑 `cell_return.py <结果> --root <原生目录> --sweep <画面程序>` | 长线每版两档各八帧，折返两档各二十帧 |

短线以每步 1 m 从 X=192 m 到 448 m 再原路返回。第 64、192、321、449 步跨界，源区在第 192 步退出、第 321 步重装。折返画面在第 0、188～196、316～324、512 步读取。对比第 i 步与第 512−i 步的相同机位，另核对零条和一万条记录的整组摘要。首次装入不计入切换分位，检查截止时间时保留第零步。短线只用来重复观察指定事件。

每行 `host` 与 `events` 逐项对应，依次为捕获常驻状态、提交时合并进度及核对容量、对齐保留单元、激活与迁移的纳秒数。四项与 `commits` 的五项之和不得超过外层提交。构建请求与预取轮询计入整步，后台准备计入各工作线程累计的 `decode_ns`。整步耗时、数据未就绪次数、实际完成时间超过截止的步数和 1 ms 提交预算分别报告。

### 分区根位姿和首帧

[本轮结论](../../Docs/决策记录.md#分区根位姿和首帧) · [原始记录](evidence/cell-activation/) · [首帧测试](../crates/xgc-host/tests/cells/activation.rs)

在 `xgc/` 执行。完整记录按固定顺序检查原生输入、身份、跨界步号、有效帧、分项、返回位置和五轮独立起步序列。

```powershell
python -B -X utf8 bench/engines/cell_return.py bench/evidence/cell-activation --activation
python -B -X utf8 bench/engines/test_grid.py GridTests.test_cell_activation_trials GridTests.test_cell_activation_rejects_reused_drive_and_changed_image
cargo test --locked -p xgc-world --test world_data --test project_attachment_stamps --lib
cargo test --locked --release -p xgc-host --features window-input,window-audio --test cells
cargo test --locked --release -p xgc-host --features window-input,window-audio --test cells first_visible_frame -- --ignored --test-threads 1 --nocapture
```

按[返程方法](#分区返程与预取)使用两棵隔离工作树分别构建 `9861bdd` 与 `eba6701` 的 `cell_route`，程序和数据存放在各自树内。使用同一份原生目录，另建与 `cell-history/` 同级的空结果目录。画面和计时按[同机互斥](../../tools/README.md#同机验证互斥)执行。以下列出采集命令中变化的部分。

| 脚本及参数 | 范围 |
|---|---|
| `cell_return.py <结果> --activation --root <原生目录> --before <旧程序>` | 零条、一万条连续压力，两个一万条折返，连续压力反向再测。记录在修改前取得 |
| `cell_history.py <结果> --root <原生目录> --programs <旧程序> <候选> --mode <模式>` | 依次取 `forward`、`reverse`、`return`、`return-reverse`、`reference`、`drive`，另按窗口锁取 `images`。零条、一条、一万条另取 `empty`、`single`、`many` 各二十对，交替旧版和候选顺序。与前十对合报时看 `-all` 行。 |
| `cell_return.py <结果> --activation --root <原生目录> --confirm <旧程序> <候选>` | 续采候选程序四次，每次单独启动，连同 `drive` 逐轮检查每步截止和每次提交。每轮扣除首装后有 78 次换区，最近秩 P99 为该轮最大值。每次往返 26 次换区，三次往返只用于定位，不算三个独立样本 |
| `cell_return.py <结果> --activation --root <原生目录> --sweep-before <旧程序>` | 再用 `--sweep <候选>`，独立记录两档折返和 TAA 序列。X、Z 方向各两个起点，默认材质和作者雨湿材质各跑 64 帧，每步两台相机分别看常驻并集和实际流送场景 |

第二条命令还会尝试重放同一份记录五次，并同时改写常驻与流送的首帧摘要。两项都要拒绝。运动输出按单通道 0～255 计，空间差和帧间残差分别对 RGB 全部通道取均值，逐段另报单通道峰值。

首帧用原生文件保存立方体、正确的局部变换和过期的全局变换。提交后不推进模拟，读取 320×180 图像。保持相机不动，再分别强制写入过期与正确的全局变换，每次用独立渲染器取图。首张图与正确参考相同，故障对照必须相差超过 200 像素。[摘录](evidence/cell-activation/root-checks.txt)还保留两个改前失败断言、修复后结果和读回摘要。

### 分区进度与跨进程回访

[版本及实测](../../Docs/决策记录.md#分区进度与跨进程回访)。从 `xgc/` 按上节分别构建四份程序，沿用同一份 256 单元的原生目录。依次比较 `37c6175` → `37f4753`、`37f4753` → `1aeb100`、`1aeb100` → `d078d5a` 的装卸实现。每次采集加 `--paired-paced`，完整节拍另外运行五次。每份配对均有十次独立进程全程、两端各八帧 GPU 读回、十次 321 步节拍对照。

短程有改动的路线独立计时。Cpu 下先用 `cargo test --locked --release -p xgc-host --features window-input,window-audio --test cells` 验证功能，再用相同命令加 `--no-run` 找到本次测试程序。Measure 独占下运行 `python -B -X utf8 bench/engines/cell_journey.py <新文件> --program <测试程序>`。每轮新建一套三单元原生文件和槽位，移车、删除子节点后在 C 存档，回 B 再读档回 C，循环 100 次。首轮保留首次写入。保存和读档分别测脚本所在完整模拟步，回访从请求到同步等候和发布完成，包含磁盘访问和解码。校验只在计时段外执行。四列依次为保存、回访、读档纳秒及本次槽位字节数。五轮各自按最近秩取 P99。

复核原始证据不需要启动窗口。

```powershell
foreach ($case in "journal","journal-fix","borrow") {
    python -B -X utf8 bench/engines/cell_commit.py "bench/evidence/cells-$case.jsonl"
}
$files = 1..5 | ForEach-Object { "bench/evidence/cell-save-drive-$_.json" }
python -B -X utf8 bench/engines/cell_commit.py bench/evidence/cells-borrow.jsonl --series @files
python -B -X utf8 bench/engines/cell_journey.py bench/evidence/cell-save-journey.json
python -B -X utf8 bench/engines/cell_journey.py bench/evidence/cell-save-repeat.json
python -B -X utf8 bench/engines/test_grid.py
```

另在 Window 互斥下按上节复跑 `motion` 与[破晓航线](../acceptance/dawnline/README.md)的 `route.py --gpu`。记录分区往返帧与原生及导出游戏的回放、画面和槽位摘要。破晓航线为常驻关卡，分区目录打包须单独验收。

### 写盘和实窗模拟

[决策与环境](../../Docs/决策记录.md#保存回执与实窗模拟)。从 `xgc/` 运行。每一版都用自己的原生源码、锁文件和独立目标目录，在 Cpu 互斥下构建。把 Cargo 打印的测试程序分别留在本树临时目录，复核 SHA-256。Windows 桌面下按[互斥说明](../../tools/README.md#同机验证互斥)进入 Measure，检查空闲负载，保持窗口无遮挡，测试前设置 `RUST_TEST_THREADS=1`。所有输出路径都须为新文件。

| 程序 | 构建命令 | 用途 |
|---|---|---|
| 分区宿主 | `cargo test --locked --release -p xgc-host --features window-input,window-audio --test cells --no-run` | `f6ab76b` 同步分项、`255685d` 首版写线程、本轮双快照。使用系统临时目录 |
| 测试播放器 | `cargo test --locked --release -p xgc-player --lib --no-run` | `6391ea6` 逐步等候与本轮双快照。用结果所在卷，另加 `--temp` 使用系统临时卷 |

[分区计时](engines/save_phases.py)用上节短程和 100 个槽位内容摘要，连续运行与 60 Hz 两档各五对。每次提交后显式等候并核对，`frame` 为发起保存的模拟步返回时间，`ready` 为等到文件完成替换的总时间。阶段墙钟用纳秒。用 `python -B -X utf8 bench/engines/save_phases.py <新文件> --programs <同步程序> <候选程序>` 采集，只给一个程序时测基线。

[实窗计时](engines/save_window.py)用 `python -B -X utf8 bench/engines/save_window.py <新文件> --programs <逐步等候程序> <候选程序>` 采集。每进程在独立用户目录生成原生场景，256 个静物交替三种网格和八色，脚本驱动一个球体，另有相机。第 60 步首次存档，至第 360 步前每 30 或 3 步写同一槽，计 10 或 100 次。每档五对，两档顺序和程序先后均逐对反转。逐轮核对写入数、字节、最后进度、同档摘要以及提交数和计时关系。保留首写。

- `frames` 为重绘开始和结束纳秒、前后模拟步、进出时有无未确认写入、是否有成功提示时间。每次重绘都须执行一次 `present`。`stages` 为交换链取帧、模拟、场景、界面和呈现各段 CPU 墙钟。`writes` 与保存顺序一一对应。
- 统计从第 60 步所在重绘结束到首个至少完成 360 步的重绘结束。`gap` 取相邻重绘结束间隔，`movement` 只在模拟实际推进时取间隔，保留中间重复画面的耗时。它们都不能推断物理屏幕扫描间隔。`ready_min_ms`、`ready_max_ms` 还计入最后一次写完所需的等待。用最后保存步的重绘开始加取帧耗时、重绘结束减渲染及合成呈现耗时夹住快照起点，加写入回执的总耗时后，与末次重绘结束取较晚值。该区间不含程序退出和验证读取。`pending` 统计进出均有未确认写入且模拟没有前进的重绘。`overlap` 记录进出均有未确认写入并推进普通步的重绘。回执尚未领取时磁盘可能已经写完。
- 每轮按最近秩计算 P99，另报五轮中位数、五对相对变化的中位数和按对重采样 10,000 次的 95% 区间。只有 10 次保存的轮次，保存 P99 等于最大值。不得将整段均速当作逐轮帧预算达标。

复核不启动窗口，省略 `--programs` 即可。

```powershell
foreach ($name in "save-split","save-worker","save-final") {
    python -B -X utf8 bench/engines/save_phases.py "bench/evidence/$name.json"
}
foreach ($disk in "hdd","ssd") {
    python -B -X utf8 bench/engines/save_window.py "bench/evidence/save-play-$disk.json"
}
python -B -X utf8 bench/engines/test_grid.py
```

### 工程和包内分区

[山路计时](engines/cell_packages.py)调用 [project_cells 测试](../crates/xgc-cli/tests/project_cells/route.rs)。用同一份 16 × 16 原生世界和 9.984 km 路线，常驻中心每步移动 8 米，跨界前约 4 步预取。三种来源各用 1、2、4 个读取线程，轮换次序，五轮共 45 个独立进程。每轮 1,249 步、78 次跨界、243 次装入、234 次卸载。每次换区核对 3 × 3 邻域和地面射线命中的持久 ID。无休眠压力不代表实际游戏帧率。新建文件后由同机读取，未清除操作系统缓存。

常规半米网格的地标可以在相邻原点间精确平移。保留[该组原始记录](evidence/cell-packages-grid.json)，另将地标的 X、Z 各增加 0.1 米，调整原文预算从 150 万字节至 160 万字节以容纳增加的 JSON 小数位，槽数和实体上限不变。两版运行时只比较同一份偏移后的原文。先在 `4a67491` 构建 `project_cells`，将测试程序另存至工作树的临时目录，再构建候选版。每次启动交替交换先后顺序。

每条 `events` 保存零基步号、阻塞接收、捕获进度和交换、整个模拟步的纳秒数。计时在设置中心位置之后、射线之前。单步含脚本宿主和物理，排除工程启动、初始化邻域、渲染和输入命令装配。分项按最近秩计算每轮 P99，78 次交换的 P99 就是最大值。报告列出各轮分位数的中位数和最差轮提交。工作线程累计含首批读取，`read_ns` 含包锁等待和清单核验，`decode_ns` 含分区摘要、JSON 解码与原型装配。进程峰值为 Windows 启动至退出最大工作集，与驻留原文预算分开。

在 `xgc/` 下使用[同机互斥](../../tools/README.md#同机验证互斥)。Cpu 阶段将 `XGC_CELL_PROJECT` 设为工程外尚不存在的绝对路径，执行 `cargo test --release --locked -p xgc-cli -p xgc-player --test project_cells -- --nocapture`，记下输出的测试程序路径。结束后取消该环境变量，执行 `cargo build --release --locked -p xgc-cli -p xgc-player --bins`。按下表分开执行。

| 模式 | 命令 |
|---|---|
| Measure | `python -B -X utf8 bench/engines/cell_packages.py <新结果.json> --exe <project_cells测试程序> --before <另存的基线程序>` |
| Window | `python -B -X utf8 acceptance/cell_route.py target/release <生成的工程> <新输出目录>` |
| 复算 | `python -B -X utf8 bench/engines/cell_packages.py bench/evidence/cell-packages.json` |

传入 `--before` 时，在结果旁生成同名 `.before.json`。复算会检查读取总量、跨界步和配对顺序。包工具摘要取自本次实际生成两边共用数据的 CLI。对照程序只读，不用它重新做包。

两次对照分别锁定一个改动。用 `4a67491` 作为基线、`7301d01` 为候选，复算 `cell-packages.json` 得到精度成本。再以 `7301d01` 为基线、静物投影优化版为候选，复算 `cell-static.json` 得到优化收益。每次复算会同时读同目录中的 `.before.json`。图像验收另从同一工程执行两次，比较 [修正后](evidence/cell-frames.json)和[优化后](evidence/cell-static-frames.json)的十帧、轨迹、存档和开关对照，时间表见[测量记录](../../Docs/决策记录.md#场景驱动的分区与读档首帧)。

[画面对照](../acceptance/cell_route.py)另用四个小分区。相同脚本驱动原生工程、目录包和移走源码与目录包后的独立导出物。用成品程序 `--verify` 验包，播放器回放 8 步加重启 2 步。要求单位四元数相机在保存、读档首帧和重启首帧得到相同像素。逐一比较轨迹、存档、GPU 和 PNG，另测替换为恒等材质函数以及关闭方向光阴影的像素差。安装测试仅改动测试程序生成的副本。

## 石廊跨区与程序编译

[工程生成](../crates/xgc-cli/tests/project_cells/town.rs)沿用 16 × 16 单元和 9.984 km 路线，每 8 米一步。每区 21 座塔、32 根路柱及地块共 128 个网格。六个[外部 GLB](../crates/xgc-cli/tests/project_cells/stone.rs)带独立 UV，塔身、柱廊、两种屋顶、柱身及顶盖共 1,408 个源三角形。每区只使用其中一种屋顶。沿用[海岸贴图和程序](../crates/xgc-render/examples/coast)，地面改变平铺倍率。第 25 步进入邻域的第一列铜顶引入另一模型和另一套贴图。1280 × 720，单采样，FXAA、天空和 1024 四级方向光阴影开启。

[播放器测试](../crates/xgc-player/src/view/town.rs)使用原生目录或独立包。排除设备创建，从打开文件到创建视图记为 `load_ns`，加第 1 步得到首帧。其后 1,248 步全画，`rows` 每行三列为模拟步、渲染调用、提交后等待队列排空的纳秒。每步三列求和再按最近秩计算 P99，另报最大值和超期数。GPU 与 CPU 可能重叠，最后一列不能单独当 GPU 帧时。此处无交换链、无节拍，未清系统文件缓存。12 处检查点在计时外回读 RGBA、保存图片、取状态和绘制数。另保留前后两次材质发布的解码、顶层上传、管线构造和纹理逻辑字节，分区统计与 Windows 进程工作集峰值。

从 `xgc/` 执行，路径用本机工作树下的绝对路径，`$work` 为新建的独立临时目录。按[互斥步骤](../../tools/README.md#同机验证互斥)分开执行。先在 `c8bbf90` 和候选版分别执行 `cargo test --release --locked -p xgc-player --lib --no-run`，将两份输出的测试程序各自另存为 `demand.exe` 和 `planned.exe`，只交给下面的测量命令。工程和导出只用候选版生成一次。

| 模式 | 命令 |
|---|---|
| Cpu | `$env:XGC_TOWN="$work/Portico"` 后执行 `cargo test --release --locked -p xgc-cli -p xgc-player --test project_cells town::create -- --ignored --exact`，结束后清除该变量 |
| Cpu | `cargo build --release --locked -p xgc-cli -p xgc-player --bins` 同步 CLI、播放器和游戏模板，然后执行 `target/release/xgc.exe export-game "$work/Portico" "$work/PorticoGame"` |
| Measure | `python -B -X utf8 bench/engines/cell_town.py "$work/pairs.json" --project "$work/Portico" --package "$work/PorticoGame/Portico.xgpak" --before "$work/demand.exe" --after "$work/planned.exe"` |
| Window | `python -B -X utf8 acceptance/town_route.py target/release "$work/Portico" "$work/pictures"` |

[配对测量](engines/cell_town.py)按来源和轮次交替顺序，五轮共 20 个新进程。复算用 `python -B -X utf8 bench/engines/cell_town.py bench/evidence/cell-town.json`。[画面回放](../acceptance/town_route.py)分开测恒等材质、移除湿铜法线、关闭实时阴影。导出后移走源工程、搬迁安装目录，启动程序验包，播放器读取单文件包，对照原生工程的轨迹和逐张 PNG。回放只渲染指定截图帧，不能用作帧时测量。

[实窗记录](engines/town_window.py)用同一单文件包和正式窗口循环，独立于离屏配对。Cpu 阶段在当前版以同一方式生成并另存播放器测试程序为 `present.exe`。Measure 下执行 `python -B -X utf8 bench/engines/town_window.py "$work/present.json" --exe "$work/present.exe" --archive "$work/PorticoGame/Portico.xgpak"`。五轮独立进程，初次呈现另列，其后从第一次重绘开始保留全部间隔。固定步按真实时间推进，出现重复画面与追帧也计入。复算时只传输出文件。

每次重绘的 `frames` 记录进入、返回时刻，相应的固定步编号以及沿用存档探针的三项保存状态。对应的 `stages` 是取交换链图像、更新、场景绘制、叠加和提交呈现五段墙钟纳秒。每轮 `p99_ms` 前三项依次为相邻重绘返回的间隔、相邻有模拟推进的重绘返回间隔以及单次重绘调用，后五项为各段。第 25 步按重绘前后模拟步范围匹配，包含追帧。呈现返回时刻无法说明显示器实际扫描时间。

另跑一组，在实窗记录命令末尾加 `--profile`，输出改为 `"$work/scope.json"`。使用相同测试程序内的 `profile_town` 入口。只打开测试构建中的调用线程计时，逐帧记录 `scene_parts`。依次为绘制列表和资源准备、照明与可见性、阴影、主通道准备、实例上传、主绘制、余下绘制和后处理。按[标记](../crates/xgc-render/src/renderer/markers.rs)顺序核对，每帧七段之和必须等于外层场景绘制。各段包含驱动调用和线程等待，不能当作显卡时间戳。

用 `python -B -X utf8 bench/engines/town_window.py bench/evidence/cell-town-phases.json` 从原始数据复算。`scene_p99_ms` 报各段独立分位数，`crossing_scene_ms` 记录第 25 步对应的七段。按重绘返回间隔从大到小选前 1%（向上取整），`tail_median_ms` 依次为从前次返回到本次进入、相邻进入、重绘调用和场景绘制的中位数。`tail_acquire_over_10ms` 是这批重绘中取交换链图像超过 10 ms 的次数。`tail_scene_ns` 只累计这批重绘的各段纳秒，除以七段总和得到各段占比。

### 设备时间与静态分组

在上一项实窗记录命令中用 `--devices` 代替 `--profile`，以新输出名运行。此模式还会开启 GPU 查询。普通实窗、只加分段、再加设备计时三组独立成文，不用三组的差异估计探针开销。

[设备记录](../crates/xgc-player/src/window/display/save_window/devices.rs)以重绘为行。每帧核对 8 个通道和 5 次提交，每个满查询集含 8,192 个槽，可记录 512 帧，一轮跨过两个查询集边界。时间戳跨查询集保留同一设备时钟，整轮返回后才回读。

- `pass_ns` 按四级方向光阴影、主绘制、天空、色调映射和 FXAA 记录各自的开始、结束纳秒。跨度取最晚结束减最早开始，可能含等待。未单独标记贴图复制、mip 和预过滤。
- `submit_ns` 为五次队列提交调用的纳秒，阴影四级共用一次。贴图逻辑字节变化时记录帧下标、变化后的驻留字节和材质分项，`textures` 第一列从零开始。
- `thread` 是窗口线程每次重绘的周期增量、内核时间和用户时间。后两项单位 100 ns，本机观察到 15.625 ms 的离散步长，只比较整段累计值。周期数不换算时间。
- [复算](engines/town_devices.py)的 `median`、`p99` 排除首次重绘，`crossing` 匹配模拟第 25 步，`tail` 使用最慢 1% 返回间隔对应的样本。各行依次为百万周期、提交合计、设备跨度、四级阴影跨度、主绘制、天空、色调映射、FXAA、CPU 场景绘制，时间单位 ms。`gpu_tail` 独立选设备跨度最慢的 1%，最后多一项色调映射结束至 FXAA 开始的间隔。

`acquire_over_10ms` 从第二次重绘起统计获取交换链图像超过 10 ms 的次数。`repeat_after_acquire_over_10ms` 只在紧随其后的那次重绘没有推进固定步时计入，可与 `repeat`、`catchup` 和 `tail_acquire_over_10ms` 交叉检查。

从 `xgc/` 运行。用同一份工程和单文件包。按各版提交以 `cargo test --release --locked -p xgc-player --lib --no-run` 生成对应测试程序，每份复制到独立文件。依次将 `05aa879`、`8403131`、`8afc978` 和 `7035cd4` 的测试程序命名为 `devices.exe`、`models.exe`、`columns.exe` 和 `sun.exe`。构建与测量分别按 Cpu、Measure 互斥执行。

```powershell
$pair = @("--package", "$work/PorticoGame/Portico.xgpak", "--before", "$work/devices.exe", "--after", "$work/sun.exe")
python -B -X utf8 bench/engines/town_reuse.py "$work/reuse.json" @pair --project "$work/Portico" --models "$work/models.exe" --columns "$work/columns.exe"
python -B -X utf8 bench/engines/town_reuse.py "$work/real.json" @pair --window
```

[离屏复测与实窗配对](engines/town_reuse.py)共用前述验收程序。离屏每种来源 6 轮，每轮 4 个程序，各相邻两轮倒序，下一对轮换首个程序。输出首帧、第 25、26 步、渲染调用中位数和 P99、整步 P99、行进累计，均取六轮中位数。另报所有行进步中的最慢一步、超期总数和进程工作集峰值。另取首尾两版实窗各五轮交替执行，关掉设备和内部分段采集。变化百分比先算每轮耗时比再取中位数，以负数表示下降，同时报下降的轮数。复算时只传相应 JSON，实窗配对另加 `--window`。[自动复验](engines/test_grid.py)还要对上原生工程、独立包和四版程序的 SHA-256，逐项比较[上批](evidence/cell-town.json)的 12 处回访、世界状态、投影和像素摘要。

保留本机的 `reuse.work`，用 `python -B -X utf8 bench/engines/town_reuse.py "$work/reuse.json" --pictures bench/evidence/cell-town-frames.json` 复核第二次回读的 576 张 PNG。逐张比对先前移走源目录后的回放摘要，同时核对独立包身份。只在同一组资源、设备和驱动上要求逐字节一致。

### 固定步采样和窗口截止

沿用同一石廊单文件包、播放线程数、FIFO 和 1280 × 720 窗口。构建方法与[设备时间与静态分组](#设备时间与静态分组)相同，分开复制 `e21e93d` 与 `756e1a3` 的测试程序。先在 Cpu 模式构建，随后按 Measure 互斥执行下列命令。普通实窗和压力实窗分别轮换顺序，两个版本在同一档位内相邻跑完。每档五对，20 个新进程，实际测量约七分钟。此处不打开设备时间戳和场景内部分段。

```powershell
python -B -X utf8 bench/engines/town_cadence.py "$work/cadence.json" --package "$work/PorticoGame/Portico.xgpak" --before "$work/pace-old.exe" --after "$work/pace-new.exe"
python -B -X utf8 bench/engines/town_cadence.py bench/evidence/cell-town-cadence.json
```

[测试入口](../crates/xgc-player/src/window/display/save_window.rs)调用正式调度。正常档不注入延迟，压力档在已完成 12 步后首次等待，其后每隔 24 步等一次，共 52 次。用睡眠请求 6 ms，发生在取交换链图像之前，单独记录实际睡眠，重绘间隔包含它，取图耗时不包含它。重复画面不会再次触发同一位置，追帧跨过位置也会在下一次重绘触发。

[逐帧记录](../crates/xgc-player/src/window/display/save_window/cadence.rs)的 `cadence.rows` 与 `frames` 同序。六列都是纳秒，依次为定时唤醒、显式重绘请求返回、固定步采样、距下一步余量、实际设置的截止时刻、注入时长。第 4、6 列为时长，其余为相对本轮起点的时刻，没有对应的唤醒或显式请求时填零。

[复算程序](engines/town_cadence.py)用相邻采样间隔、上次余量和四步上限逐行重建固定步数，校验每次余量。相邻两次采样之间，以上次采样时刻加上次余量为目标。请求返回早于目标记为提前请求，当前采样未推进模拟记为重复，推进至少两步记为追帧。各 `_ms` 数组依次为中位数、最近秩 P99 和最大值。

- `offset_ms` 为采样加余量减实际截止，`wake_ms` 为定时唤醒减上次设置的截止，`request_ms` 和 `sample_ms` 分别为请求返回和本次采样相对目标的偏差。首绘不计入分位数。
- `delay_ms` 仅汇总实际注入的时长。另统计提前请求的重复、紧接注入后的重复。两项可能重叠。不能把重复总数都归因于注入，也不能把两档混为同一组样本。

同一命令还用 `matched_tail` 复查普通档修正版。每轮保留首帧之后全部相邻返回间隔，按最长 1% 向上取整。仅当其他轮至少三次经过相同的起止模拟步时才配对，逐项取这些对照帧的中位数。重复画面参加排序，无法配对的独立计数。按[一米路线](engines/cell_route.py)的换区米数除以 8 向上取整再加 1，得到脚本换区步。按重绘结束时已完成的模拟步标记换区和后一步。

`tail_ms` 和 `control_ms` 依次为相邻返回间隔、相邻进入间隔、取图、模拟、场景绘制、合成、呈现、上帧场景绘制的中位数。前者取慢帧，后者取每帧的对照，`slower` 按列计慢帧大于对应对照的次数。只用于定位，不能作为一次独立性能复测。见[同一步对照](../../Docs/决策记录.md#石廊的固定步采样与重绘截止)。

有设备记录时，将 `--probe bench/evidence/cell-town-deadline.json` 加到上面复算命令末尾。该文件来自 Core `93c0256` 的测试程序，使用[设备采集](#设备时间与静态分组)的 `--devices` 模式另跑五轮。只与相同包、设备、读取量和终点状态的记录关联，配对始终在探针自己的五轮内完成。按相同方法选取各轮最长 1%，先在全部重绘中选，再按结束步分换区、后一步和其他三组。重复帧和不足三个对照的帧计入 `missing`，仅有三个对照的帧计入 `three`。

每项输出慢帧中位数、逐帧对照的中位数和慢帧耗时更高的对数。窗口线程周期以百万计，其他时间均为 ms。七段 CPU 墙钟从列表到其余绘制，含提交调用。五次提交之和已在相应阶段内。设备跨度是八个通道最早开始到最晚结束的时间差，包含通道之间的空档。FXAA 前间隔单独取 FXAA 起点减色调映射终点，可能重叠。见[换区附近的实测](../../Docs/决策记录.md#换区相邻两步的窗口线程与设备跨度)。

### 换区后的静态分组

用[分组复验](engines/town_batches.py)核对主通道与四级投影是否只在网格内容变化时重建。沿用[石廊原生工程和单文件包](#固定步采样和窗口截止)，保留同一份 `Portico` 和 `PorticoGame/Portico.xgpak`。在各版的 `xgc/` 执行 `cargo test --release --locked -p xgc-player --lib --no-run`。按[互斥约定](../../tools/README.md#同机验证互斥)在 Cpu 模式分别构建 `7869002` 与 `65f1459`，将命令输出的测试程序各自复制为下列两个文件，工作路径为本树内绝对路径。再在 Measure 模式运行。

```powershell
python -B -X utf8 -u bench/engines/town_batches.py "$work/versions" --project "$work/Portico" --package "$work/PorticoGame/Portico.xgpak" --before "$work/batch-base.exe" --after "$work/batch-keep.exe"
python -B -X utf8 bench/engines/town_batches.py bench/evidence/cell-town-batches
```

1. 单独为两次[工作量回放](../crates/xgc-player/src/view/town.rs)设置 `XGC_BATCH_TRACE`。离屏逐步遍历所有网格，比较前后行序、实体 ID 和全局变换的十个浮点位模式。不得把这两次回放的耗时混入性能对照。
2. [逐步记录](evidence/cell-town-batches/trace.json)每行依次为原点 X 和 Z、网格列版本是否变化、非变换版本是否变化、网格行或变换是否变化、重新提取的绘制项数、重建主批次与阴影批次数、主实例与阴影矩阵上传字节、绘制项数、主绘制次数、视锥剔除实例数、级联数、投影绘制次数、各级剔除实例总数。阴影四级共享矩阵。用 8 米路线、单元边长、铜顶分界列和实例布局独立检查每行。
3. 关闭逐行比较，[离屏](evidence/cell-town-batches/offline.json)分别采集原生和单文件包各五对，轮换来源和版本顺序。每次 1,249 步，按换区当步、后一步和其余步分别取模拟、绘制、排空的中位数。核对十二处回访记录，并与[搬迁后画面](evidence/cell-town-frames.json)逐张核对 PNG。
4. [实窗](evidence/cell-town-batches/window.json)只用同一单文件包跑五对。重绘计时沿用[窗口定义](engines/town_window.py)，关闭设备探针和延迟注入。核对程序、包、终点世界哈希和分区读取量。见[分组实测](../../Docs/决策记录.md#换区后的重复分组与上传)。

同两版用[动态实窗步骤](#十万动态物体的帧时)构建 `grid_bench`，分别保留为 `grid-prior.exe` 和 `grid-keep.exe`。独占测量，使用 `stability.py`。默认单线程 100,000 用默认参数。另两次传 `--threads 8 --count 175000` 和 `--threads 8 --count 200000`，分别使用独立的新目录。保留各次的 `samples.jsonl`，按物体数命名。五对 100 帧短测和候选各 6,000 帧长测均核对相同机位 PNG、独立物体数量、实际工作线程和原始微秒。

### 邻区贴图的提前解码

[测量脚本](engines/town_maps.py)复用石廊、不带逐行探针。按上一节的 Cpu 构建和 Measure 独占步骤，用 `65f1459` 的同一份 `batch-keep.exe` 与 `04545dd` 的 `maps-run.exe`，在 `xgc/` 运行以下命令。第一个命令需要全新的结果目录，第二个命令另采五轮[设备探针](evidence/cell-town-maps/devices.json)，第三个命令只复核已提交的结果。探针按前一节相同的场景设置，逐轮核对第 25 步装表与窗口最终读数，按相同模拟步配对最慢 1% 的返回间隔。

```powershell
python -B -X utf8 -u bench/engines/town_maps.py "$work/maps-measure" --project "$work/Portico" --package "$work/PorticoGame/Portico.xgpak" --before "$work/batch-keep.exe" --after "$work/maps-run.exe"
python -B -X utf8 -u bench/engines/town_window.py "$work/maps-measure/devices.json" --exe "$work/maps-run.exe" --archive "$work/PorticoGame/Portico.xgpak" --devices
python -B -X utf8 bench/engines/town_maps.py bench/evidence/cell-town-maps --probe bench/evidence/cell-town-maps/devices.json
```

- [离屏](evidence/cell-town-maps/offline.json)在每种来源各做五对，交替先后顺序。保留每步模拟、CPU 绘制和等待 GPU 的纳秒数。对比第 25 步首次使用铜顶、第 21 至 25 步累计绘制、去首帧的整步 P99 与全程累计。每次回放核对 12 处世界与像素哈希，另对照[搬迁后 PNG](evidence/cell-town-frames.json)。
- [实窗](evidence/cell-town-maps/window.json)为同一单文件包五对，无额外时间戳插桩。新程序在计时结束后读出最后一次装表统计 `last_material`，沿用[窗口定义](engines/town_window.py)定位包含第 25 步的重绘。跨多步时重绘时间包括其余工作。
- `decoded_layers` 为本次上传使用的解码层数。其中 `prefetched_layers` 是后台完成并通过原文核对的层数，`prefetched_source_bytes` 和 `prefetched_decode_us` 只计这些命中。未命中或被取消的推测工作不在这两个累计数内。`decode_us` 只计本次更新线程的同步解码。`upload_us` 含数组检查、原文比较、复制、写入和生成多级纹理的提交时间。不能把后台时间和主线程时间相加作为帧耗时。见[预取实测](../../Docs/决策记录.md#邻区贴图的提前解码)。

### 天空管线与场景附件

[石廊天空测量](engines/town_sky.py)沿用上一节的项目、归档、构建和独占规则。先在 Cpu 模式分别由 `1eae63e` 和 `4c9f23c` 构建同一 Release 播放器测试入口，复制为 `sky-before.exe` 和 `sky-after.exe`。在 `xgc/` 中用 Measure 模式执行实测。第一步和第三步另开设备探针，不参与第二步的性能配对。

```powershell
python -B -X utf8 -u bench/engines/town_window.py "$work/sky-dev-before.json" --exe "$work/sky-before.exe" --archive "$work/PorticoGame/Portico.xgpak" --devices
python -B -X utf8 -u bench/engines/town_sky.py "$work/sky-route" --project "$work/Portico" --package "$work/PorticoGame/Portico.xgpak" --before "$work/sky-before.exe" --after "$work/sky-after.exe"
python -B -X utf8 -u bench/engines/town_window.py "$work/sky-dev-after.json" --exe "$work/sky-after.exe" --archive "$work/PorticoGame/Portico.xgpak" --devices
Copy-Item -LiteralPath "$work/sky-dev-before.json" -Destination "$work/sky-route/before.json"
Copy-Item -LiteralPath "$work/sky-dev-after.json" -Destination "$work/sky-route/after.json"
python -B -X utf8 bench/engines/town_sky.py "$work/sky-route"
python -B -X utf8 bench/engines/town_sky.py bench/evidence/cell-town-sky-target
```

- [离屏](evidence/cell-town-sky-target/offline.json)每种来源各五对，[实窗](evidence/cell-town-sky-target/window.json)五对。记录整程天空创建数，复用材质、分区、画面和 GPU 工作量检查。实窗初次重绘在第一个固定步之前，次数按实际重绘数计算。
- [修正前](evidence/cell-town-sky-target/before.json)与[修正后](evidence/cell-town-sky-target/after.json)的探针各五轮。`devices.sky_builds` 的四列为从零开始的重绘序号、目标格式、采样数、创建耗时 ns。核对事件在对应 CPU 阶段内。天空仍须每帧绘制。`devices.batches` 记录提取行数、主通道和阴影重建的批次数、投射体上传字节数。按实际到达的单元核对重建，追帧或重复重绘按同一位置规则处理。
- 最慢 1% 取相邻返回间隔排序。场景各段先按帧配对，再取中位数。天空创建占比先用每帧总创建耗时除以同帧场景时间，去首帧后按轮取中位数。见[实测与限制](../../Docs/决策记录.md#天空管线与场景附件)。

动态回归沿用 `65f1459` 的 `grid-keep.exe`，修正版从 `4c9f23c` 用 `cargo build --locked --release -p xgc-player --example grid_bench` 生成，复制为 `grid-sky.exe`。按[动态实窗步骤](#十万动态物体的帧时)在独占时段执行。每个目录的 `samples.jsonl` 分别保存为 `grid-100000.jsonl`、`grid-175000.jsonl`、`grid-200000.jsonl`、`coast.jsonl`、`coast-long.jsonl`、`coast-control.jsonl`，再用 `python -B -X utf8 bench/engines/test_grid.py` 核对原始微秒、实际工作线程、帧数和图像。海岸短测和长测分别评定。单次长测顺序为修正版、对照版。

```powershell
python -B -X utf8 bench/engines/stability.py "$work/sky-grid-100000" "$work/grid-keep.exe" "$work/grid-sky.exe"
python -B -X utf8 bench/engines/stability.py "$work/sky-grid-175000" "$work/grid-keep.exe" "$work/grid-sky.exe" --threads 8 --count 175000
python -B -X utf8 bench/engines/stability.py "$work/sky-grid-200000" "$work/grid-keep.exe" "$work/grid-sky.exe" --threads 8 --count 200000
python -B -X utf8 bench/engines/window_shadows.py "$work/sky-coast" "$work/grid-keep.exe" "$work/grid-sky.exe" --count 20736 --identical --rounds 5 --surface crates/xgc-render/examples/coast --surface-all
python -B -X utf8 bench/engines/window_shadows.py "$work/sky-coast-long" "$work/grid-sky.exe" --count 20736 --identical --long --surface crates/xgc-render/examples/coast
python -B -X utf8 bench/engines/window_shadows.py "$work/sky-coast-control" "$work/grid-keep.exe" --count 20736 --identical --long --surface crates/xgc-render/examples/coast
```

### 混合刚体的阴影与主绘制

沿用[天空实验](#天空管线与场景附件)的原工程、独立包、构建与独占方式。从 `16e6051` 和 `b1e5487` 分别构建 Release 测试播放器 `sh-before.exe` 和 `sh-after.exe`，在 `xgc/` 下执行。首尾各五轮设备探针，中间是原工程和独立包各五对离屏及独立包五对实窗。只在首尾启用探针。每次重跑用全新的输出路径。

```powershell
python -B -X utf8 -u bench/engines/town_window.py "$work/sh-dev-before.json" --exe "$work/sh-before.exe" --archive "$work/PorticoGame/Portico.xgpak" --devices
python -B -X utf8 -u bench/engines/town_sky.py "$work/sh-route" --project "$work/Portico" --package "$work/PorticoGame/Portico.xgpak" --before "$work/sh-before.exe" --after "$work/sh-after.exe"
python -B -X utf8 -u bench/engines/town_window.py "$work/sh-dev-after.json" --exe "$work/sh-after.exe" --archive "$work/PorticoGame/Portico.xgpak" --devices
Copy-Item -LiteralPath "$work/sh-dev-before.json" -Destination "$work/sh-route/before.json"
Copy-Item -LiteralPath "$work/sh-dev-after.json" -Destination "$work/sh-route/after.json"
python -B -X utf8 bench/engines/town_shadow.py "$work/sh-route"
python -B -X utf8 bench/engines/town_shadow.py bench/evidence/cell-town-rigid
```

[核验脚本](engines/town_shadow.py)要求两端天空管线各创建一次，用逐步清单复核换区时机与投射体矩阵字节。`devices.shadow_ns` 的各列按 `shadow_labels` 排列，单位为纳秒。依次记录选灯与场景范围、级联拟合、可见性与深度目标、投射体准备、矩阵打包、实例上传、命令编码、队列提交。八段合计不得超过外层阴影墙钟，最后一段必须包含设备提交调用。首帧不参与重建帧中位数。分别统计每轮所有换区，以及相邻返回间隔最长 1% 中能匹配同一模拟步对照的换区。只有未启用设备探针的[实窗](evidence/cell-town-rigid/window.json)用于正式配对。

动态对照沿用 `4c9f23c` 的 `grid-sky.exe`，从 `b1e5487` 构建同一 `grid_bench` 示例为 `grid-sh.exe`。每个实测目录的 `samples.jsonl` 对应[证据目录](evidence/cell-town-rigid)中去掉 `sh-` 的同名文件。海岸 208 × 117 档沿用 192 × 108 档的三模型、八材质、四级实时投影、作者 WGSL 和六层贴图。每个程序各对照四个运动相位下的关闭、512、1024、4096 阴影图，再核对程序间逐字节一致。长测单进程独立进行。

```powershell
python -B -X utf8 bench/engines/stability.py "$work/sh-grid-100000" "$work/grid-sky.exe" "$work/grid-sh.exe"
python -B -X utf8 bench/engines/stability.py "$work/sh-grid-175000" "$work/grid-sky.exe" "$work/grid-sh.exe" --threads 8 --count 175000
python -B -X utf8 bench/engines/stability.py "$work/sh-grid-200000" "$work/grid-sky.exe" "$work/grid-sh.exe" --threads 8 --count 200000
python -B -X utf8 bench/engines/window_shadows.py "$work/sh-coast" "$work/grid-sky.exe" "$work/grid-sh.exe" --count 20736 --identical --rounds 5 --surface crates/xgc-render/examples/coast --surface-all
python -B -X utf8 bench/engines/window_shadows.py "$work/sh-coast-large" "$work/grid-sky.exe" "$work/grid-sh.exe" --count 24336 --identical --rounds 5 --surface crates/xgc-render/examples/coast --surface-all
python -B -X utf8 bench/engines/window_shadows.py "$work/sh-coast-long" "$work/grid-sh.exe" --count 20736 --identical --long --surface crates/xgc-render/examples/coast
python -B -X utf8 bench/engines/window_shadows.py "$work/sh-coast-control" "$work/grid-sky.exe" --count 20736 --identical --long --surface crates/xgc-render/examples/coast
python -B -X utf8 bench/engines/window_shadows.py "$work/sh-coast-large-long" "$work/grid-sh.exe" --count 24336 --identical --long --surface crates/xgc-render/examples/coast
python -B -X utf8 bench/engines/test_grid.py
```

同一对程序另跑[阶段诊断](engines/coast_trace.py)。用 `--programs` 打开逐帧探针，输出 `profile.jsonl`，各自归档为 `profile.jsonl` 和 `profile-large.jsonl`。总时间取下一帧开始时刻，最后一个标记略早，各段之和不能晚于下一帧。检查主通道每帧上传 (物体数 + 1) × 96 字节。对照长短测回读，若有差异，用同一脚本的 `differences` 记录图像哈希和变动通道，坐标从左上角零起。见[实测](../../Docs/决策记录.md#混合刚体的阴影与主绘制)。

```powershell
python -B -X utf8 bench/engines/coast_trace.py "$work/sh-profile" --programs "$work/grid-sky.exe" "$work/grid-sh.exe" --count 20736 --surface crates/xgc-render/examples/coast
python -B -X utf8 bench/engines/coast_trace.py "$work/sh-profile-large" --programs "$work/grid-sky.exe" "$work/grid-sh.exe" --count 24336 --surface crates/xgc-render/examples/coast
python -B -X utf8 bench/engines/coast_trace.py bench/evidence/cell-town-rigid/profile.jsonl
python -B -X utf8 bench/engines/coast_trace.py bench/evidence/cell-town-rigid/profile-large.jsonl
```

### 混合模型的变换更新

沿用[混合刚体](#混合刚体的阴影与主绘制)的独占时段、同一份海岸材质和上两版实窗程序。从 `90d547b` 构建 `grid-mr.exe`。对 20,736 与 24,336 两档各跑五轮，程序每轮正反序交替。每个普通目录归档 `samples.jsonl`，探针目录归档 `profile.jsonl`，文件名均取目录名加 `.jsonl`，见[原始记录](evidence/coast-motion)。`tile-coast` 两档为另一次已撤掉的网格顺序实验，复现条件见[决策记录](../../Docs/决策记录.md#混合模型的变换更新)。

```powershell
foreach ($count in 20736,24336) {
    $suffix = if ($count -eq 20736) { "" } else { "-large" }
    python -B -X utf8 bench/engines/window_shadows.py "$work/mr-coast$suffix" "$work/grid-sky.exe" "$work/grid-sh.exe" "$work/grid-mr.exe" --count $count --identical --rounds 5 --surface crates/xgc-render/examples/coast --surface-all
    if ($LASTEXITCODE) { throw 'coast' }
}
foreach ($count in 20736,24336) {
    $suffix = if ($count -eq 20736) { "" } else { "-large" }
    python -B -X utf8 bench/engines/coast_trace.py "$work/mr-profile$suffix" --programs "$work/grid-sh.exe" "$work/grid-mr.exe" --count $count --surface crates/xgc-render/examples/coast
    if ($LASTEXITCODE) { throw 'profile' }
}
```

### 刚体范围与实例流

沿用[石廊和海岸的输入及构建方式](#混合刚体的阴影与主绘制)，在 `xgc/` 下执行。用 `4ae7f7c` 构建 Release 的 `grid-mx.exe` 和 `mx-player.exe`。海岸用 `90d547b` 为对照，石廊用 `16e6051`，单批平移用 `4c9f23c`。所有实窗均需独占。按顺序取不同输出目录，逐条核对退出码。短测先取不带探针的正式配对。两档各做一次独立长测，之后才开启分段记录。

```powershell
$surface = 'crates/xgc-render/examples/coast'
foreach ($count in 20736,24336) {
    $suffix = if ($count -eq 20736) { "" } else { "-large" }
    python -B -X utf8 bench/engines/window_shadows.py "$work/mx-coast$suffix" "$work/grid-mr.exe" "$work/grid-mx.exe" --count $count --identical --rounds 5 --surface $surface --surface-all
    if ($LASTEXITCODE) { throw 'coast' }
}
foreach ($count in 20736,24336) {
    $suffix = if ($count -eq 20736) { "" } else { "-large" }
    python -B -X utf8 bench/engines/window_shadows.py "$work/mx-coast$suffix-long" "$work/grid-mx.exe" --count $count --identical --long --surface $surface
    if ($LASTEXITCODE) { throw 'long' }
}
foreach ($count in 20736,24336) {
    $suffix = if ($count -eq 20736) { "" } else { "-large" }
    python -B -X utf8 bench/engines/coast_trace.py "$work/mx-profile$suffix" --programs "$work/grid-mr.exe" "$work/grid-mx.exe" --count $count --surface $surface
    if ($LASTEXITCODE) { throw 'profile' }
}
```

石廊复用[对照探针](evidence/cell-town-rigid/before.json)。核对播放器、包、设备、终态与读取量。新一轮仍重跑两端的离屏与正式实窗。将新版设备探针放到本次输出目录的 `after.json`，三档平移仍各做五对，再单测候选 6,000 帧。

```powershell
python -B -X utf8 -u bench/engines/town_sky.py "$work/mx-route" --project "$work/Portico" --package "$work/PorticoGame/Portico.xgpak" --before "$work/sh-before.exe" --after "$work/mx-player.exe"
python -B -X utf8 -u bench/engines/town_window.py "$work/mx-dev-after.json" --exe "$work/mx-player.exe" --archive "$work/PorticoGame/Portico.xgpak" --devices
Copy-Item -LiteralPath "$work/mx-dev-after.json" -Destination "$work/mx-route/after.json"
python -B -X utf8 bench/engines/town_shadow.py "$work/mx-route" --before-probe "$work/sh-dev-before.json"
python -B -X utf8 bench/engines/stability.py "$work/mx-grid-100000" "$work/grid-sky.exe" "$work/grid-mx.exe"
python -B -X utf8 bench/engines/stability.py "$work/mx-grid-175000" "$work/grid-sky.exe" "$work/grid-mx.exe" --threads 8 --count 175000
python -B -X utf8 bench/engines/stability.py "$work/mx-grid-200000" "$work/grid-sky.exe" "$work/grid-mx.exe" --threads 8 --count 200000
```

单进程的 `--identical` 只比较本次调用中的画面，跨进程要再跑 [`--reference`](engines/coast_trace.py)。它会核对相同材质、同一二进制、设备、采样计划、全部 16 张回读和误差。24,336 档首轮长测差异保留在[差异清单](evidence/cell-town-packed/coast-large-delta.json)。用 `coast_trace.differences` 比较两次输出中的 `1-grid-mx`，保存坐标、通道、原值与哈希。再单独复跑两端。普通目录的 `samples.jsonl` 和探针目录的 `profile.jsonl` 按去掉 `mx-` 后的目录名加 `.jsonl` 归档。见[实测](../../Docs/决策记录.md#刚体范围与实例流)。

```powershell
python -B -X utf8 bench/engines/window_shadows.py "$work/mx-coast-large-reference" "$work/grid-mr.exe" --count 24336 --identical --long --surface $surface
python -B -X utf8 bench/engines/window_shadows.py "$work/mx-coast-large-repeat" "$work/grid-mx.exe" --count 24336 --identical --long --surface $surface
$ev = 'bench/evidence/cell-town-packed'
python -B -X utf8 bench/engines/town_shadow.py $ev --before-probe bench/evidence/cell-town-rigid/before.json
python -B -X utf8 bench/engines/coast_trace.py "$ev/coast-long.jsonl" --reference "$ev/coast.jsonl"
foreach ($run in 'reference','repeat','long') {
    python -B -X utf8 bench/engines/coast_trace.py "$ev/coast-large-$run.jsonl" --reference "$ev/coast-large.jsonl"
    Write-Output "$run exit $LASTEXITCODE"
}
python -B -X utf8 bench/engines/test_grid.py
```

对归档中 `coast-large-long` 和 `coast-large-repeat` 的命令均应非零退出，指出 `512-0`，`coast-large-reference` 应通过。回归测试核对历史失败仍能检出。新采集出现任一差异都须报告，不能用复跑替换原始样本。

### 海岸阴影回读的分层定位

从 `4ae7f7c` 和 `8877865` 分别构建 Release 示例 `grid_bench`，命名为 `grid-mx.exe` 和 `grid-px.exe`。在 `xgc/` 下执行，沿用[上一轮](#刚体范围与实例流)的工程材质目录、设备、独占和隔离设置。每组使用全新目录。每个 `帧数/线程数` 对应一个独立进程，先预热 24 帧，再运行指定帧数，最后重放 4 种阴影配置的 4 个相位。只比图，帧时不作性能结论。

[采集工具](engines/coast_probe.py)使用 `--key 尺寸-相位` 设置子进程的 `XGC_GRID_PROBE`。只在该次回读时同步读出[分层结果](../crates/xgc-render/src/renderer/replay.rs)，运行计时和其余相位沿用正常渲染。无 `--key` 时只对照 16 张最终图。场景使用 24,336 档，需核对原始程序和材质文件哈希。复验旧证据直接执行第二段命令，重新编译的程序另用名字，不能覆盖旧二进制或替换原始记录。

```powershell
$ref = 'bench/evidence/cell-town-packed/coast-large.jsonl'
$surface = 'crates/xgc-render/examples/coast'
python -B -X utf8 bench/engines/coast_probe.py "$work/px-first" $ref --exe "$work/grid-mx.exe" --surface $surface --runs 100/8 400/8 1000/8 2000/8 3000/8
python -B -X utf8 bench/engines/coast_probe.py "$work/px-threads" $ref --exe "$work/grid-mx.exe" --surface $surface --runs 6000/1 6000/8
python -B -X utf8 bench/engines/coast_probe.py "$work/px-stages" $ref --exe "$work/grid-px.exe" --surface $surface --key 512-0 --runs 100/8 6000/8 6000/1
python -B -X utf8 bench/engines/coast_probe.py "$work/px-direct" $ref --exe "$work/grid-px.exe" --surface $surface --runs 100/8 6000/8
python -B -X utf8 bench/engines/coast_probe.py "$work/px-normal" $ref --exe "$work/grid-px.exe" --surface $surface --key 1024-0 --runs 100/8 6000/1 6000/8
```

`probe.jsonl` 的每行记录程序与材质摘要、实际设备、网格与运行长度、全部最终图摘要以及可选的分层长度和摘要。每张最终图都对照同一份历史短测，五层数据在组内对照首轮。输出按帧数、线程数、变化的中间层和变化的图像排列。有任一差异时进程返回非零。每次都需检查退出码，核对是否集齐指定各轮，检查失败原因和[实际差异](../../Docs/决策记录.md#海岸阴影回读的分层定位)。

```powershell
$ref = 'bench/evidence/cell-town-packed/coast-large.jsonl'
$ev = 'bench/evidence/coast-replay'
foreach ($name in 'first','threads','stages','direct','normal','fma') {
    python -B -X utf8 bench/engines/coast_probe.py "$ev/$name.jsonl" $ref
    Write-Output "$name exit $LASTEXITCODE"
}
python -B -X utf8 bench/engines/test_grid.py
```

另有本机的原始读回时，给对应命令增加 `--hdr-delta "$work/px-stages/0-grid-px-100-8/24336-512-0.hdr" "$work/px-stages/2-grid-px-6000-1/24336-512-0.hdr"`，核对两份文件都属于本组并逐通道复算。输出首行的[差异清单](evidence/coast-replay/hdr-delta.json)存放两个完整哈希、左上起零基坐标、通道、两个半精度编码和对应数值。采集程序与回归的退出码分开解释，历史失败必须能被检出。

同理，1024 档用 `px-normal/0-grid-px-100-8` 和 `px-normal/1-grid-px-6000-1` 中的 `24336-1024-0.hdr` 对照[该档差异](evidence/coast-replay/hdr-normal-delta.json)。未采用的 `grid-fma.exe` 仅修改[决策记录](../../Docs/决策记录.md#海岸阴影回读的分层定位)列出的一个直接光表达式。以同样的 `--key 512-0 --runs 100/8 100/1` 记录，`0-grid-fma-100-8` 和原版 `0-grid-px-100-8` 的逐通道差异分别见 [HDR](evidence/coast-replay/hdr-fma-delta.json) 和 [RGBA](evidence/coast-replay/fma-delta.json)。后者通过 `coast_trace.differences` 比较两端实际输出目录。

本轮归档的 `first` 和 `direct` 应完整匹配，`threads`、`stages`、`normal` 和 `fma` 应报告差异并返回 1。检查时区分正常列出的差异和异常退出，每次新采集独立验收。

### 海岸投射体矩阵与设备时间戳

沿用[分层定位](#海岸阴影回读的分层定位)的工作目录、材质和独占条件。分别从 `f3b0697`、`293bd62`、`1d205db` 构建 Release 示例 `grid_bench`，保留为 `grid-cs.exe`、`grid-cp.exe`、`grid-cg.exe`。脚本使用本节对应的版本。正式帧时不设置任何 `XGC_GRID_*` 诊断变量。两档均先跑基线分段，再单独交替测正式帧时，之后重新交替测分段。长测按 20,736 基线、候选，24,336 候选、基线运行。各命令使用空的新目录，实际设备、文件哈希和原始样本见[本轮记录](evidence/coast-casters/)。

```powershell
$surface = 'crates/xgc-render/examples/coast'
$a = "$work/grid-cs.exe"
$b = "$work/grid-cp.exe"
$c = "$work/grid-cg.exe"
foreach ($n in 20736,24336) {
  python -B -X utf8 bench/engines/coast_trace.py "$work/before-$n" --count $n --surface $surface --shadows --programs $a
}
foreach ($n in 20736,24336) {
  python -B -X utf8 bench/engines/window_shadows.py "$work/pair-$n" $a $b --count $n --identical --surface $surface --surface-all --rounds 5
}
foreach ($n in 20736,24336) {
  python -B -X utf8 bench/engines/coast_trace.py "$work/profile-$n" --count $n --surface $surface --shadows --programs $a $b
}
foreach ($n in 20736,24336) {
  $order = if ($n -eq 20736) { $a,$b } else { $b,$a }
  foreach ($bin in $order) {
    $name = [IO.Path]::GetFileNameWithoutExtension($bin)
    python -B -X utf8 bench/engines/window_shadows.py "$work/long-$name-$n" $bin --count $n --identical --surface $surface --long
    python -B -X utf8 bench/engines/coast_trace.py "$work/long-$name-$n/samples.jsonl" --reference "$work/pair-$n/samples.jsonl"
  }
}
foreach ($bin in $a,$b) {
  $name = [IO.Path]::GetFileNameWithoutExtension($bin)
  python -B -X utf8 bench/engines/coast_probe.py "$work/layers-$name" "$work/pair-24336/samples.jsonl" --exe $bin --surface $surface --layers --key 1024-0 --runs 100/8 6000/1 6000/8
  python -B -X utf8 bench/engines/coast_probe.py "$work/small-$name" "$work/pair-20736/samples.jsonl" --exe $bin --surface $surface --layers --key 1024-0 --runs 100/8 6000/8
}
foreach ($n in 20736,24336) {
  python -B -X utf8 bench/engines/coast_trace.py "$work/device-$n" --count $n --surface $surface --device --programs $c
}
```

`--shadows` 记录 24 帧预热和 100 帧采样的八段阴影计时，核对每个物体和接收墙的 96 字节主实例及 64 字节投射矩阵。每帧先将 `bounds` 与 `pack` 相加，再按轮取中位数。合并后先写矩阵，`pack` 只剩接收缓冲的成本。配对百分比使用同轮的候选值除以基线值后减一，最后取五轮中位数。可以直接对 `profile-20736.jsonl` 或 `profile-24336.jsonl` 加 `--shadows` 重算。

`--device` 增加设备的 `TIMESTAMP_QUERY` 请求，核对每帧 4 个方向光通道、1 个实例通道、1 个显示转换通道和 3 次队列提交。记录从预热开始的纳秒区间，到最后一帧计时结束才回读。设备跨度取最晚结束减最早开始，可能包含中间的等待。提交耗时属于调用线程，不能与 GPU 时间相加。用 `coast_trace.py bench/evidence/coast-casters/device-24336.jsonl --device` 重算。

`--layers` 在 16 张正式图之后重建指定姿态，逐次读取原光照、基色、法线、金属度、粗糙度、仅环境、仅直射、关闭投影的直射和恢复光照，共 9 张线性 HDR。重放的首尾都必须与游戏 HDR 对齐。各层是单独渲染的诊断视图，不能当作同一片元内部的中间寄存器。长短测不符按原标准报错，使用 `coast_trace.differences` 和 `coast_probe.hdr_delta` 从本地成对原图导出差异。复核归档及负例运行 `python -B -X utf8 bench/engines/test_grid.py`。

同一轮还检查四个运动相位的投射深度，并复跑单模型基准。以下命令继续在 `xgc/` 下使用同一个 `$work`。每张原始深度图都要和同名 `.frame` 一起保留在本地。第 0 相位使用上面的分层回放，第 1 至第 3 相位分别重启进程。在 `Frame` 的字节偏移 256 读取四个列主序光源矩阵，将裁剪空间的八个角逆变换到世界 Z 轴。另按深度纹素是否小于清屏值 1 计数，保留分层哈希。

```powershell
foreach ($n in 20736,24336) {
  $tag = if ($n -eq 20736) { 'small' } else { 'layers' }
  $ref = "$work/pair-$n/samples.jsonl"
  $zero = "$work/$tag-grid-cp"
  python -B -X utf8 bench/engines/coast_probe.py "$zero/probe.jsonl" $ref --depth-coverage "$zero/0-grid-cp-100-8/$n-1024-0.depth"
  foreach ($i in 1,2,3) {
    $dest = "$work/depth-$n-$i"
    python -B -X utf8 bench/engines/coast_probe.py $dest $ref --exe $b --surface $surface --key "1024-$i" --runs 100/8
    python -B -X utf8 bench/engines/coast_probe.py "$dest/probe.jsonl" $ref --depth-coverage "$dest/0-grid-cp-100-8/$n-1024-$i.depth"
  }
}
python -B -X utf8 bench/engines/stability.py "$work/grid-100000" $a $c
python -B -X utf8 bench/engines/stability.py "$work/grid-175000" $a $c --threads 8 --count 175000
python -B -X utf8 bench/engines/stability.py "$work/grid-200000" $a $c --threads 8 --count 200000
```

原始差异、空级联和计时断言都在 [test_grid.py](engines/test_grid.py) 中。运行该脚本会重算每帧是否超期及各轮 P99。单模型和海岸共用可执行文件，单模型档关闭阴影，不能用于推算多模型写实场景的上限。

### 方向光空级联与分段投射

在 `xgc/` 下，沿用[海岸投射体矩阵与设备时间戳](#海岸投射体矩阵与设备时间戳)的依赖、隔离、互斥和 Release 构建。三份程序名与源码依次为 `grid-ec`（`634ecc7`，完整投射）、`grid-es`（`3bd65e0`，整层判空）及 `grid-ef`（`5de9405`，分段投射）。使用本节对应的测量脚本。工作量文件保留预热、采样及截图期每帧的方向光绘制调用数和累计剔除实例数。执行前清除其它 `XGC_GRID_*` 变量。每次新采集用空目录，归档的[完整样本](evidence/coast-cascades/)只作只读复核。

`XGC_GRID_LAYOUT=coast` 保留平铺的 20,736 或 24,336 个旋转和平移的物体及一面接影墙。`terraces` 取 24,336 档，将前 12、接着 72、再 200 个物体分别放到离相机 5、14、30 米的三层，保留原有运动与材质。各级仍清屏，平台每帧四级都需绘制三个模型。正式帧时、带 CPU 和 GPU 标记的分段、计时后的图像诊断分别运行。五轮短测每轮预热 24 帧、采样 100 帧，第二、四轮交换程序顺序。长测每进程另跑 6,000 帧。下例复跑 24,336 档平台的第二次优化，可替换场景、规模和两份程序。首次优化对应 `grid-ec` 与 `grid-es`。

```powershell
$n = 24336
$env:XGC_GRID_LAYOUT = 'terraces'
$surface = 'crates/xgc-render/examples/coast'
$a = "$work/grid-es.exe"
$b = "$work/grid-ef.exe"
$trial = "$work/ef-depth"
python -B -X utf8 bench/engines/coast_trace.py "$trial-before" --count $n --surface $surface --device --programs $a
python -B -X utf8 bench/engines/window_shadows.py "$trial-pair" $a $b --count $n --identical --rounds 5 --surface-all --surface $surface
python -B -X utf8 bench/engines/coast_trace.py "$trial-device" --count $n --surface $surface --device --programs $a $b
foreach ($bin in $a,$b) {
  $tag = [IO.Path]::GetFileNameWithoutExtension($bin)
  python -B -X utf8 bench/engines/cascade_views.py "$trial-$tag" --exe $bin --surface $surface --layout $env:XGC_GRID_LAYOUT --count $n
  python -B -X utf8 bench/engines/window_shadows.py "$trial-long-$tag" $bin --count $n --surface $surface --identical --long
  python -B -X utf8 bench/engines/coast_trace.py "$trial-long-$tag/samples.jsonl" --reference "$trial-pair/samples.jsonl"
}
python -B -X utf8 bench/engines/cascade_views.py "$trial-pair/samples.jsonl" --compare "$trial-device/profile.jsonl"
python -B -X utf8 bench/engines/cascade_views.py "$trial-pair/samples.jsonl" --verify "$trial-grid-es/depth.jsonl" "$trial-grid-ef/depth.jsonl"
Remove-Item Env:XGC_GRID_LAYOUT
```

[逐层核对](engines/cascade_views.py)对 1024² 的四个相位分别启动进程。覆盖 16 张最终图、帧参数、主实例、投射体、线性 HDR、深度分层及第 0 相位的 9 项材质和光照重放。逐层清屏值按整层浮点 1.0 的哈希核对。`--compare` 按程序、轮次与工作量比对独立组，只在无探针的一组计算整帧 P99，交换链取帧和设备各列来自另一组。空层和有内容的层分别检查，计时前后始终保留矩阵上传。完整投射程序出现 512 第 0 相位差异时，使用同一档 `coast` 配置与 `coast_probe.py` 的 `--key 512-0 --layers --runs 100/8 6000/8` 复查。对照使用当次短测的 `samples.jsonl`。

分段程序若遇到同一差异，同样在海岸使用 `--key 512-0 --layers --runs 100/8 6000/8`，对照须换成包含该程序的短测。对平台另跑窗口线程长测。这里 `--long` 与 `--device` 互斥，现有时间戳采集上限为含预热 1,024 帧。单独记录 CPU，分析超期帧时核对每帧各段与原始时长。

```powershell
$env:XGC_GRID_LAYOUT = 'terraces'
python -B -X utf8 bench/engines/coast_trace.py "$trial-call" --programs $b --count 24336 --surface $surface --long --shadows
python -B -X utf8 bench/engines/coast_trace.py "$trial-call/profile.jsonl" --reference "$trial-pair/samples.jsonl"
Remove-Item Env:XGC_GRID_LAYOUT
```

两档海岸的第二次改动各增测 3 组五对，沿用正式配对命令，每组单独指定空目录。用[成对复算](engines/surface_report.py)合并完整进程，拒绝不同计划或同一文件重复计入。对现有证据执行下列命令。以整对为单位重采样 10,000 次，输出配对变化量和 95% 区间。

```powershell
foreach ($n in 20736,24336) {
  $root = "bench/evidence/coast-cascades/ef-coast"
  python -B -X utf8 bench/engines/surface_report.py --combine "$root-pair-$n.jsonl" "$root-repeat2-$n.jsonl" "$root-repeat3-$n.jsonl" "$root-repeat4-$n.jsonl"
}
```

在仓库根运行 `python -B -X utf8 xgc/bench/engines/test_grid.py` 复验原始证据和失败判据。运行 `cargo test --release --manifest-path xgc/Cargo.toml --locked -p xgc-render --lib --test static_edits` 检查边界、投射体原始序号、相机改变与空层重新出现。

### 近远交错与方向光索引

在 `xgc/` 执行，沿用[方向光空级联与分段投射](#方向光空级联与分段投射)的 Release 构建和独占要求。用 `8190160` 的 `grid_bench` 作为 `grid-ix.exe`，`a3e6143` 作为 `grid-ik.exe`。脚本用本节对应版本。预先测量的 `grid-ij.exe` 与后者的运行时代码一致，编译期整除检查从 `is_multiple_of` 改成取余，以满足工作区最低 Rust 版本，另更新注释和测试。两次构建的摘要与结果分开核验。

先测交错基线，再分别测交错、连续平台和海岸。每档 24,336 个独立运动物体，固定三个模型、八个材质和一面接影墙。交错场景仅把分配持久 ID 的顺序从行优先改成列优先。相同逻辑格号使用相同位置、模型、材质和运动。改变排列后不能直接比较整块矩阵缓冲，`--order` 会按模型恢复接影墙、平移、基向量与外观、投射体顺序，同时检查原始记录和恢复后的摘要。以下用空目录采集。每次调用分别检查退出码。

```powershell
$surface = 'crates/xgc-render/examples/coast'
$a = "$work/grid-ix.exe"
$b = "$work/grid-ik.exe"
$old = "bench/evidence/coast-cascades/ec-terraces-24336-views.jsonl"
$env:XGC_GRID_LAYOUT = 'interleaved'
python -B -X utf8 bench/engines/coast_trace.py "$work/ix-before" --programs $a --count 24336 --surface $surface --device
python -B -X utf8 bench/engines/window_shadows.py "$work/ix-long" $a --count 24336 --identical --long --surface $surface
foreach ($scene in 'interleaved','terraces','coast') {
  $env:XGC_GRID_LAYOUT = $scene
  $suffix = if ($scene -eq 'interleaved') { '' } else { "-$scene" }
  $t = "$work/ik$suffix"
  $v = "$work/ix$suffix-view"
  python -B -X utf8 bench/engines/cascade_views.py $v --exe $a --count 24336 --surface $surface --layout $scene
  python -B -X utf8 bench/engines/cascade_views.py "$t-view" --exe $b --count 24336 --surface $surface --layout $scene
  python -B -X utf8 bench/engines/window_shadows.py "$t-pair" $a $b --count 24336 --surface $surface --surface-all --identical --rounds 5
  python -B -X utf8 bench/engines/coast_trace.py "$t-device" --programs $a $b --count 24336 --surface $surface --device
  python -B -X utf8 bench/engines/window_shadows.py "$t-long" $b --count 24336 --surface $surface --identical --long
  $ref = "$t-pair/samples.jsonl"
  python -B -X utf8 bench/engines/cascade_views.py $ref --verify "$v/depth.jsonl" "$t-view/depth.jsonl"
  python -B -X utf8 bench/engines/cascade_views.py $ref --compare "$t-device/profile.jsonl"
  python -B -X utf8 bench/engines/coast_trace.py "$t-long/samples.jsonl" --reference $ref
}
Remove-Item Env:XGC_GRID_LAYOUT
foreach ($tag in 'ix','ik') {
  $size = if ($tag -eq 'ix') { 1024 } else { 8 }
  python -B -X utf8 bench/engines/cascade_views.py "$work/$tag-view/order.jsonl" --order "$work/$tag-view" $old --group-size $size
}
python -B -X utf8 bench/engines/cascade_views.py "$work/ik-sweep.jsonl" --sweep "$work/ik-view" "$work/ik-terraces-view" "$work/ik-coast-view"
```

[`--sweep` 离线试算](engines/caster_counts.py)先核对各姿态的帧参数和投射矩阵摘要。`groups` 为跳过全空级联后逐组判断的次数，`spans` 各档分别记录粗判段数和仍需逐组判断的次数。这里对整段判定的结果额外逐组核验，未改变运行时。

用同一命令在第一次候选上只测交错布局，`ij-pair` 与 `ik-pair` 共用同一份基线和四相位对照。`ix-long` 与两次交错短测分别核对。长短测不同时保留失败，按[分层定位](#海岸阴影回读的分层定位)用 `--layers --key 1024-3 --runs 100/8 6000/8` 在同一布局复跑两端。原始差异按像素坐标和通道导出。归档见[交错实测](evidence/interleaved-casters/)，运行 `python -B -X utf8 bench/engines/test_grid.py` 复验。

正式候选将诊断移至第 12 张。按实窗顺序先取 1024 和关闭阴影各四相位，再取 512 的前三个相位。保留前 11 张常规读回，检查 512 第 3 相位的五项中间结果，不追加分层重画。

```powershell
$env:XGC_GRID_LAYOUT = 'interleaved'
python -B -X utf8 bench/engines/coast_probe.py "$work/ik-late" "$work/ik-pair/samples.jsonl" --exe $b --surface $surface --key 512-3 --runs 100/8 6000/8
Remove-Item Env:XGC_GRID_LAYOUT
```

复测两档原布局时在相同设置下各另跑 3 组五对正式短测。把各组 `samples.jsonl` 分别保存为 `ik-<布局>-repeat2.jsonl` 至 `repeat4.jsonl`，保留首批。复算首批和各次重复的配对变化与重采样区间。

```powershell
foreach ($scene in 'terraces','coast') {
  $r = "bench/evidence/interleaved-casters/ik-$scene"
  python -B -X utf8 bench/engines/surface_report.py --combine "$r-pair.jsonl" "$r-repeat2.jsonl" "$r-repeat3.jsonl" "$r-repeat4.jsonl"
}
```

### 方向光范围分层和尾帧读回

延续[近远交错](#近远交错与方向光索引)的三个布局、程序隔离和实窗互斥，统一用本节脚本。在 `xgc/` 执行。分别从 `53903ac`、`f338e24`、`93658ff` 构建 `grid-ik.exe`、`grid-il.exe`、`grid-im.exe`。第一份实测程序沿用上轮二进制，摘要以记录为准。每次采集写到新目录。首批分别单测基线，之后每个版本每种布局各做五对正式交替和五对独立诊断。按设备中位数的中位数报告，对比取同轮相除再取中位数。每步确认退出状态，严格图像不同时保留失败记录和差异。

```powershell
$surface = 'crates/xgc-render/examples/coast'
$a = "$work/grid-ik.exe"
$scenes = 'terraces','interleaved','coast'
foreach ($scene in $scenes) {
  $env:XGC_GRID_LAYOUT = $scene
  python -B -X utf8 bench/engines/coast_trace.py "$work/il-$scene-before" --programs $a --device --count 24336 --surface $surface
}
foreach ($tag in 'il','im') {
  $b = "$work/grid-$tag.exe"
  foreach ($scene in $scenes) {
    $env:XGC_GRID_LAYOUT = $scene
    $t = "$work/$tag-$scene"
    python -B -X utf8 bench/engines/window_shadows.py "$t-pair" $a $b --identical --rounds 5 --surface-all --count 24336 --surface $surface
    python -B -X utf8 bench/engines/coast_trace.py "$t-device" --programs $a $b --device --count 24336 --surface $surface
    python -B -X utf8 bench/engines/cascade_views.py "$t-pair/samples.jsonl" --compare "$t-device/profile.jsonl"
  }
}
foreach ($scene in $scenes) {
  $env:XGC_GRID_LAYOUT = $scene
  $t = "$work/im-$scene"
  $old = if ($scene -eq 'interleaved') { 'ik' } else { "ik-$scene" }
  python -B -X utf8 bench/engines/cascade_views.py "$t-view" --exe $b --layout $scene --count 24336 --surface $surface
  python -B -X utf8 bench/engines/cascade_views.py "$t-pair/samples.jsonl" --verify "bench/evidence/interleaved-casters/$old-view.jsonl" "$t-view/depth.jsonl"
  python -B -X utf8 bench/engines/window_shadows.py "$t-long" $b --identical --long --count 24336 --surface $surface
  python -B -X utf8 bench/engines/coast_trace.py "$t-long/samples.jsonl" --reference "$t-pair/samples.jsonl"
}
$env:XGC_GRID_LAYOUT = 'interleaved'
$t = "$work/im-interleaved"
python -B -X utf8 bench/engines/coast_probe.py "$t-final" "$t-pair/samples.jsonl" --exe $b --surface $surface --final-hdr --runs 100/8 6000/8
Remove-Item Env:XGC_GRID_LAYOUT
```

`targets_ns` 统计阴影目标准备、分组剔除与可见索引更新，已包含在 `shadows_ns` 中。`--final-hdr` 与中途探针、分层重放互斥。16 张图全部呈现后读取一次最后仍驻留的线性场景颜色，固定为 4096 档第 3 相位，文件为 `24336-4096-3.hdr`。它不包含全分辨率阴影深度。独立检查 16 张最终图和尾帧的线性摘要，必要时再用 `--hdr-delta` 比较。复查[存档](evidence/caster-spans/)用 `python -B -X utf8 bench/engines/test_grid.py`。

连续平台再与 `8190160` 对应的 `grid-ix.exe` 各做四批五对。每批先跑该对照，第 2 至 4 批再跑上一轮对照。另起一组交错、海岸交替追加，每档各三批五对。每批复用上面的 `window_shadows.py` 正式短测参数，仅改对照程序与输出目录。保留首批记录，合计每个对照 20 对。可在 `xgc/` 直接复算。

```powershell
$r = 'bench/evidence/caster-spans'
foreach ($scene in 'terraces','interleaved','coast') {
  $t = "$r/im-$scene"
  python -B -X utf8 bench/engines/surface_report.py --combine "$t-pair.jsonl" "$t-repeat2.jsonl" "$t-repeat3.jsonl" "$t-repeat4.jsonl"
}
$t = "$r/im-terraces"
python -B -X utf8 bench/engines/surface_report.py --combine "$t-ix1.jsonl" "$t-ix2.jsonl" "$t-ix3.jsonl" "$t-ix4.jsonl"
```

交错另做四批五对，将两个程序参数互换，让分层版先启动。按程序名保留每一对和每轮原始顺序，两版各先启动 20 次。单独复算后，再按首批基线的方向合并 40 对。普通 `--combine` 仍拒绝起测方向相反的批次。

```powershell
$t = "$r/im-interleaved"
$forward = "$t-pair.jsonl","$t-repeat2.jsonl","$t-repeat3.jsonl","$t-repeat4.jsonl"
$reverse = "$t-reverse1.jsonl","$t-reverse2.jsonl","$t-reverse3.jsonl","$t-reverse4.jsonl"
python -B -X utf8 bench/engines/surface_report.py --balanced @forward @reverse
```

### 混合刚体缓冲复用与定长写入

沿用[方向光范围分层](#方向光范围分层和尾帧读回)的实窗互斥和构建条件。在 `xgc/` 执行，每批使用空目录。按 `93658ff`、`8f4199f`、`82baedd`、`dc546af` 分别构建并保留 `grid-im.exe`、`grid-ja.exe`、`grid-jb.exe`、`grid-jc.exe`。首份程序沿用上轮同一文件。程序和作者输入摘要见[原始数据](evidence/rigid-packing/)。仅在指定 `--packing` 时采集工作线程时钟，独立于正式测量和 GPU 分段。

```powershell
$surface = 'crates/xgc-render/examples/coast'
$env:XGC_GRID_LAYOUT = 'interleaved'
python -B -X utf8 bench/engines/coast_trace.py "$work/ja-interleaved-pack" --programs "$work/grid-ja.exe" --packing --count 24336 --surface $surface
foreach ($tag in 'jb','jc') {
  $pre = if ($tag -eq 'jb') { 'ja' } else { 'jb' }
  $old = if ($tag -eq 'jb') { 'im' } else { 'jb' }
  $a = "$work/grid-$old.exe"
  $b = "$work/grid-$tag.exe"
  $env:XGC_GRID_LAYOUT = 'interleaved'
  python -B -X utf8 bench/engines/coast_trace.py "$work/$tag-interleaved-pack" --programs "$work/grid-$pre.exe" $b --packing --count 24336 --surface $surface
  foreach ($scene in 'interleaved','terraces','coast') {
    $env:XGC_GRID_LAYOUT = $scene
    $t = "$work/$tag-$scene"
    python -B -X utf8 bench/engines/window_shadows.py "$t-pair" $a $b --identical --rounds 5 --surface-all --count 24336 --surface $surface
    python -B -X utf8 bench/engines/coast_trace.py "$t-device" --programs $a $b --device --count 24336 --surface $surface
    python -B -X utf8 bench/engines/cascade_views.py "$t-view" --exe $b --layout $scene --count 24336 --surface $surface
    python -B -X utf8 bench/engines/shadow_regions.py "$t-pair/samples.jsonl" "$t-regions.json" --frames "$t-pair/1-grid-$tag"
    python -B -X utf8 bench/engines/cascade_views.py "$t-pair/samples.jsonl" --compare "$t-device/profile.jsonl"
    python -B -X utf8 bench/engines/cascade_views.py "$t-pair/samples.jsonl" --verify "$work/$old-$scene-view/depth.jsonl" "$t-view/depth.jsonl"
  }
}
foreach ($scene in 'interleaved','terraces','coast') {
  $env:XGC_GRID_LAYOUT = $scene
  $t = "$work/jc-$scene"
  python -B -X utf8 bench/engines/window_shadows.py "$t-long" $b --identical --long --count 24336 --surface $surface
  python -B -X utf8 bench/engines/coast_trace.py "$t-long/samples.jsonl" --reference "$t-pair/samples.jsonl"
}
Remove-Item Env:XGC_GRID_LAYOUT
foreach ($count in 100000,175000,200000) {
  $threads = @()
  if ($count -ne 100000) { $threads = @('--threads','8') }
  python -B -X utf8 bench/engines/stability.py "$work/jc-grid-$count" "$work/grid-im.exe" $b --count $count @threads
}
```

每步检查退出状态，任何不一致单独保留。首个 `--verify` 的基线可用 `bench/evidence/caster-spans/im-<布局>-view.jsonl`。各组 `samples.jsonl`、`profile.jsonl` 和 `depth.jsonl` 按所在目录名归档。复查执行 `python -B -X utf8 bench/engines/test_grid.py`。对归档的 `*-pack.jsonl` 执行 `coast_trace.py <路径> --packing`，按整帧时间从每进程抽最慢五帧，五个区间依次是初始化主缓冲、准备投射体缓冲与分组任务、派发到首任务、全部任务跨度和末任务到返回。首任务前、末任务后的两个区间包含调度和合并成本。并发任务单独汇总，不加入墙钟。

`shadow_regions.py` 对候选进程的 16 张 RGBA 先核对正式摘要，再按同相位 4096 档与关投影图的 RGB 最大通道差 ≥ 8 划区。每相位分别存区内外通道绝对差的完整直方图，按相邻两相位的区域并集和补集分拆帧差。两区合并须逐项还原全图计数、绝对差、平方差和相邻相位残差。省略 `--frames` 时从配对记录和保存的直方图重算结果。

### 方向光双参考与连续镜头

[硬阴影证据](evidence/shadow-filter)保留改前设备记录、无插桩短测、独立设备计时、深度分层、区域直方图、逐帧重投影和单模型双向对照。以下命令从 `xgc/` 运行。实窗沿用独占测量，两个程序须从各自提交构建。每次采集使用空目标路径。三种布局分别设为 `interleaved`、`terraces`、`coast`。相同材质及贴图加载到两端。正式短测与设备探针各自交替五对，不能混用时间。

```powershell
$env:XGC_GRID_LAYOUT = 'interleaved'
$surface = 'crates/xgc-render/examples/coast'
python -B -X utf8 bench/engines/window_shadows.py $pair $before $after --shadow-filter --rounds 5 --surface-all --surface $surface --count 24336
python -B -X utf8 bench/engines/coast_trace.py $device --programs $before $after --shadow-filter --device --surface $surface --count 24336
python -B -X utf8 bench/engines/cascade_views.py $view --exe $after --layout $env:XGC_GRID_LAYOUT --surface $surface --count 24336
python -B -X utf8 bench/engines/shadow_filter.py "$pair/samples.jsonl" $regions --capture
python -B -X utf8 bench/engines/window_shadows.py $long $after --identical --long --surface $surface --count 24336
```

`--shadow-filter` 仅接受同材质的两程序五轮，固定首版 4096² 计算 `errors`，另存自身参考的 `own_errors` 用于长测对齐。[区域校验](engines/shadow_filter.py)再将末版 4096² 用于两版，分别以该参考和关闭阴影图的 RGB 最大通道差至少 8 划区，时间统计取相邻区域并集。保留区外误差。关闭阴影帧、主实例、投射体、光照参数、深度层、材质属性、环境光和无阴影直接光仍须相同。常规性能改动继续使用 `--identical`。

[相机序列](engines/shadow_motion.py)在两个构建下分别设置 `XGC_SHADOW_TRACK=1` 与 `XGC_SHADOW_SWEEP` 为各自的新输出目录，运行 `cargo test --locked --release -p xgc-render --test shadow_sweep`。313 个姿态包含原 25 个姿态。离线采集另需 NumPy，复核归档不依赖它。

```powershell
python -B -X utf8 bench/engines/test_shadow_motion.py
python -B -X utf8 bench/engines/shadow_motion.py $motion --capture $oldTrack $newTrack
python -B -X utf8 bench/engines/shadow_motion.py $motion
```

每帧留存八张原始 RGBA 的摘要，以两版 2048² 分别为共同参考。矩阵按列存储。对无阴影图的非黑像素，从相机像素中心逆投影到静态盒体，再投影至前帧。四邻域同面才计算同点残差。其余分为最近点同面但邻域跨界、最近点异面或未命中、视锥外。异面可能包括刚显露的表面，不能全部视为去遮挡。第 0 帧只存全图 RGB 绝对差总和，后续 `scores` 依次为全图总和、四区总和、同点有符号残差经双线性重投影后的变化绝对值总和、原屏幕位置的残差变化总和。每项分别除以对应像素数的三倍。连续镜头不计时。

[单模型复测](engines/dynamic_pairs.py)另起独占窗口并清除上述环境变量。用 `python -B -X utf8 bench/engines/dynamic_pairs.py $plain --programs $before $after` 采集十对 8 线程 17.5 万动态物体，各 24 帧预热、100 帧采样。再换新目录加 `--trace` 采集独立分段。正逆序各五对，单独传入已有的 `samples.jsonl` 可复算。两轮全量上传后，每帧仅上传 16 字节乘实体数的位置流。

若长测出现尖峰，另用 `coast_trace.py $trace --programs $after --long --shadows --surface $surface --count 24336` 保留 6,000 帧 CPU 分段。若回读不一致，用 `coast_probe.py $probe "$pair/samples.jsonl" --exe $after --surface $surface --runs 100/8 6000/8 --key 1024-3` 逐层检查，再换目录把 `--key 1024-3` 改为 `--final-hdr`，仅在 16 张图全部呈现之后读取 4096² 的最后一帧。两命令的脚本路径均相对 `bench/engines/`，与原程序使用相同布局。诊断进程不代替正式样本，程序必须按自身摘要和同侧回读比对。

跨原点回归在两个版本使用同一份 [shadows.rs](../crates/xgc-render/tests/shadows.rs) 采集夹具。分别将 `XGC_ORIGIN_PROBE` 指向已建好的空目录，运行 `cargo test --locked --release -p xgc-render --test shadows moving_origin -- --nocapture` 并保留 UTF-8 日志。改前超过峰值门槛时测试返回非零，必须保留两处原点的完整记录。用 `python -B -X utf8 bench/engines/origin_history.py $record --before $oldFolder $oldLog --after $newFolder $newLog` 从 128 对 HDR 与显示结果复算两版各 64 帧的误差，需 NumPy。关闭采集后正常验证仍用原峰值上限 16。

### 局部变换登记与运动斜边

在 `xgc/` 目录分别构建两版 `cargo test --release --locked -p xgc-world --test transform_dirty --no-run`、`cargo build --release --locked -p xgc-player --example grid_bench` 和 `cargo test --release --locked -p xgc-render --test mixed_motion --test taa --test shadows --no-run`。用不同文件名保存 Cargo 输出的可执行文件，目录均须独立。按[同机互斥](../../tools/README.md#同机验证互斥)先用 Cpu 构建、Window 串行回读，计时时用 Measure 检查背景负载。沿用本树的本机数据隔离和单个测试线程。

```powershell
python -B -X utf8 bench/engines/transform_queue.py $single --programs $oldQueue
python -B -X utf8 bench/engines/transform_queue.py $paired --programs $oldQueue $newQueue
python -B -X utf8 bench/engines/dynamic_pairs.py $trace --programs $oldGrid $newGrid --trace
python -B -X utf8 bench/engines/stability.py $one $oldGrid $newGrid --count 100000
python -B -X utf8 bench/engines/stability.py $eight $oldGrid $newGrid --count 175000 --threads 8
python -B -X utf8 bench/engines/stability.py $large $oldGrid $newGrid --count 200000 --threads 8
```

[局部变换](../crates/xgc-world/tests/transform_dirty.rs)在同一 17.5 万实体世界分别按均匀间隔改 32、2,048、4,096 及全部局部位置。各自预热 24 帧，记录 100 帧逐键写入和取出变动键的纳秒数。逐帧检查首触顺序、数量、取键模式和轮换位置。复核合计耗时先逐帧相加再取中位。实窗单模型沿用各档原有工作线程、上传量、读回及 6,000 帧长测标准。三模型实窗沿用[四级阴影](engines/window_shadows.py)的交错场景，在 208×117 外增加 256×128，一格一个独立运动物体。两程序使用 `--identical --surface-all --surface crates/xgc-render/examples/coast`，长测仅传候选并把 `--surface-all` 换为 `--long`。

登记轮次的回绕用 `cargo test --locked -p xgc-world --lib sparse_touch_survives_all_marker_values`。同一轮按同一顺序写两遍，两轮之间额外空取一次。隔满 65,535 个非空轮次再写稀疏实体。正式对照另测三档单模型和带阴影的混合实窗。诊断 32,768 体时将 `XGC_GRID_LAYOUT` 设为 `interleaved`，执行 `python -B -X utf8 bench/engines/coast_trace.py $out --programs $grid --surface crates/xgc-render/examples/coast --count 32768 --shadows --device`，结束清除该变量。按帧对齐调用线程和设备区间，设备与调用线程时间不得相加。

复核任务分配时在 `--programs` 后按原版、候选顺序提供两个程序，并追加 `--packing`。对每帧按 `i % 3` 轮流分配 32,768 个动态体，第一组另有接影墙。三个模型末段各 684、683、682 个实例。检查任务区间和实际写入量，并保留 `profile.jsonl`。该诊断独立于无探针的正式实窗成绩。

```powershell
$env:XGC_TAA_MOTION = $capture
cargo test --release --locked -p xgc-render --test taa moving_edges
Remove-Item Env:XGC_TAA_MOTION
cargo test --release --locked -p xgc-render --test taa revealed_wall -- --nocapture
python -B -X utf8 bench/engines/taa_edges.py $record --capture $capture
python -B -X utf8 bench/engines/taa_edges.py $oldRecord $newRecord
python -B -X utf8 bench/engines/taa_mixed.py $mixed --programs $oldMixed $newMixed
```

蓝墙显露测试只比较上下边界之外的中央 16 行。对同一抖动的零历史画面，筛选从红色前景转为蓝色背景的像素，检查混合历史后红通道误差是否超过一级。另保留双原点回归 `cargo test --release --locked -p xgc-render --test shadows moving_origin -- --nocapture` 的两行 `ORIGIN` 数据，分别核对空间、相邻帧和单通道峰值。

每版各运行一次上述[运动斜边](../crates/xgc-render/tests/taa.rs)采集。输出目录必须尚不存在，读取原始像素需要 NumPy。128² 同抖动、历史权重为零与默认权重两路，另用无抖动 1024² 画面按 8×8 子像素平均作显示值参考。逐帧保留摘要并核对两版控制画面。前 8 帧预热，后 56 帧分上下半屏统计每通道平均绝对差、同一屏幕位置的相邻帧有符号残差变化绝对值。参考从非黑变为纯黑的像素单列刚显露背景误差。该项是轮廓测试，不能据此推断同面运动矢量的精度。

[混合场景](../crates/xgc-render/tests/mixed_motion.rs)另起进程启用 TAA，880 个运动体和一面接影墙，三种模型、四种材质参数、四级 512² 阴影，1280×720。每轮预热 24 帧再测 100 帧，墙钟包含每帧 GPU 等待，单独报告 TAA 设备时间。计时结束才读取末帧场景 HDR 和显示结果。两版 HDR、投射工作量与同版输出分别要求一致。独占计时脚本只给原版时先量一轮，给两个程序时交替五对。

### 投射体端点与显示取整

从 `xgc/` 按[同机互斥](../../tools/README.md#同机验证互斥)逐次执行，正式和带探针的实窗都选 `Measure`，渲染库 GPU 测试选 `Window`。沿用[局部变换登记与运动斜边](#局部变换登记与运动斜边)的两版 Release 程序与混合档。下例中 `$old` 与 `$new` 指向两份实窗程序，`$shots` 指向原版参与的同布局、同材质 24,336 体五对短测 `samples.jsonl`，`$trace` 和 `$view` 分别为新的输出目录。各命令单独检查退出码。

```powershell
$env:XGC_GRID_LAYOUT = 'interleaved'
python -B -X utf8 bench/engines/coast_trace.py $trace --programs $old $new --surface crates/xgc-render/examples/coast --count 32768 --shadows --device --packing
python -B -X utf8 bench/engines/coast_probe.py $view $shots --exe $old --surface crates/xgc-render/examples/coast --key 1024-3 --layers --runs 100/8 6000/8 6000/8
Remove-Item Env:XGC_GRID_LAYOUT
$env:RUST_TEST_THREADS = '1'
cargo test --locked -p xgc-render --lib half_float_to_srgb -- --nocapture
```

`coast_trace.py` 也接受已归档的 `profile.jsonl` 加 `--device --packing`。先按工作线程排序并拒绝重叠，在全帧首个任务开始至最后一个结束之间，分别统计每个线程的首任务前、写入求盒、任务内合并、相邻任务间和末任务后。未接到任务的线程计入首任务前。五段总和必须等于任务跨度的八倍。输出先逐帧除以八，再对每段取中位，不能相加推算整帧。

分层重放发现差异时 `coast_probe.py` 以非零状态退出。保留 `probe.jsonl`，传 `--hdr-delta` 和同一相位两份原始 `.hdr`，逐像素对照 `.rgba`。离屏测试将 0 到 0x3cff 的半精度位型直接送入同一条显示转换管线，关闭曲线和光晕，曝光为 1。每条 `XGC_SRGB` 之后的 JSON 按 0 到 255 顺序记录设备首次输出该值时的输入位型。按不大于输入的最大阈值还原该机的字节结果。两种目标格式分别记录，不能用其他设备的阈值替换。整图摘要仍严格比较。[本轮证据](evidence/caster-endpoints)由 `python -B -X utf8 bench/engines/test_grid.py` 复核。

### 网格索引与跨区天空

从 `xgc/` 按[互斥约定](../../tools/README.md#同机验证互斥)执行。沿用[运动斜边](#局部变换登记与运动斜边)的三档实窗、混合着色器和双原点对照，在[投射体端点](#投射体端点与显示取整)的 `interleaved` 32,768 体五对设备记录上做分层重放。用 `Measure`，两版各执行一次下列第一条命令，`$grid` 分别指向这两版程序，`$view` 每次用新目录。第二条只读复核，可在 `Cpu` 锁下使用。

```powershell
python -B -X utf8 bench/engines/coast_probe.py $view $trace/profile.jsonl --exe $grid --surface crates/xgc-render/examples/coast --key 1024-3 --layers --runs 100/8
python -B -X utf8 bench/engines/coast_trace.py $trace/profile.jsonl --neighbors
```

`--neighbors` 先核验全部设备记录，每帧取六个通道结束时间的最大值，减去同进程前一帧的最大值。每轮起点用最后一个预热帧，末帧不与下一轮配对。调用线程按整帧是否超过 1/60 秒分组，复算本帧和紧接一帧的更新、层级、取帧和阴影中位数。两只时钟各自求差。设备结束间隔无法代表最终扫描上屏时间。正式验收仍逐帧使用无探针实窗。

在 `Window` 下执行以下独立命令。用本树临时数据目录和单测试线程。天空原始输出目录必须尚不存在。复现改前时把同一份 [sky_motion.rs](../crates/xgc-render/tests/sky_motion.rs) 放入独立的原版测试树，保留其断言失败前写出的全部文件。索引对照只用同一测试的网格生成和测量部分，在原版读取 `b.size()` 并检查每索引四字节。候选读取 `b.buffer.size()` 并额外检查位宽。保留 `XGC_INDEX` 后的 JSON。

```powershell
cargo test --locked -p xgc-render --lib mesh_index_storage_follows_referenced_vertices -- --nocapture
$env:XGC_SKY_TRAVEL = $capture
cargo test --locked -p xgc-render --test sky_motion -- --nocapture
Remove-Item Env:XGC_SKY_TRAVEL
```

以 `--release` 重跑天空采集，目录分开。离线读原始图时需要 NumPy。以旧版的静止位置旋转镜头作第一组，每一组独立比较同朝向的移动路线。用 `python -B -X utf8 bench/engines/sky_motion.py $before $after --capture $oldFolder $newFolder` 生成两份新记录。每行保留当前图和参考图 SHA-256、不同像素数、RGB 绝对差之和、峰值、相邻帧有符号残差变化绝对值之和。每帧核验覆盖、路线、历史参与和帧序。用 `python -B -X utf8 bench/engines/sky_motion.py bench/evidence/index-sky/kr-sky.jsonl bench/evidence/index-sky/ks-sky.jsonl bench/evidence/index-sky/kt-sky.jsonl` 复核原版、仅部分修复版与最终版。[原始计时与回读摘要](evidence/index-sky)的跨版本检查随 `test_grid.py` 执行。

本轮追加复测在同一次 `Measure` 独占中执行。先用 `interleaved` 32,768 体按顺序运行带设备和任务探针的五对、无探针五对、候选无探针长测、带探针五对。再设 `XGC_GRID_LAYOUT=coast`，用 24,336 体运行无探针五对和候选长测。程序固定，输出目录每步独立。用 `coast_trace.py $long/samples.jsonl --reference $short/samples.jsonl` 逐组检查。首组 24,336 体交错布局独立长测仍会触发三张画面不符，按 `coast_trace.differences` 比较短测与长测各自的候选 `1-grid-kt` 目录，保留实际不同的全部像素及两端摘要。

### 刚体运动与驻留边界

从 `xgc/` 执行。先依[同机互斥约定](../../tools/README.md#同机验证互斥)在 `Cpu` 下编译。两版独立保存程序，用空目录接收原始文件。以下 `$before` 和 `$after` 为短测目录，`$long` 为长测目录，`$oldGrid` 和 `$grid` 为改前和改后的 Release `grid_bench`。在线计时全程用 `Measure`。Windows 调用线程采样仅供诊断。

```powershell
$env:XGC_GRID_LAYOUT = 'interleaved'
$coast = 'crates/xgc-render/examples/coast'
python -B -X utf8 bench/engines/coast_trace.py $before --count 32768 --programs $oldGrid --surface $coast --packing --device
python -B -X utf8 bench/engines/coast_trace.py $after --count 32768 --programs $grid --surface $coast --packing --device --thread
python -B -X utf8 bench/engines/coast_trace.py $long --count 32768 --programs $grid --surface $coast --long --thread
python -B -X utf8 bench/engines/coast_trace.py $long/profile.jsonl --reference $after/profile.jsonl
Remove-Item Env:XGC_GRID_LAYOUT
```

`--thread` 让每帧在起点、实体更新后、层级后、取帧后、渲染结束和事件处理后读取调用线程的累计周期、内核与用户时间。预热也记，计时区间内不写盘。检查读数单调性后按帧拆分，保留同一进程的前后帧。线程周期不能直接换算墙钟时间，100 ns 是计数单位，系统更新粒度可能大于一帧。该记录不能代替工作线程调度跟踪。

刚体图像验证用 `Window`。对同一版[测试场景](../crates/xgc-render/tests/rigid_motion.rs)分别链接两版渲染器。通过 `XGC_RIGID_MOTION` 指向新目录运行 `moving_coplanar_materials_follow_their_entities`，完成后移除环境变量。改前版本预期在写完图像后无法通过零误差断言。每组 96 帧，128²，物体每帧水平移动两个像素，往返三次。逐帧按位移对齐两条 58 × 28 的内部色带，同时检查零历史输入、静止历史混合与运动区通道绝对差。外轮廓、旋转和露出区域另用[运动斜边](#局部变换登记与运动斜边)对照。

```powershell
python -B -X utf8 bench/engines/rigid_motion.py $oldJson $newJson --capture $oldBars $newBars
cargo test --locked --release -p xgc-render --lib --test mixed_motion --no-run --message-format json
```

从编译结果中保存各版 `mixed_motion` 和库测试程序的独立副本。先在改动求盒代码之前运行单版，再对两版换序五对。每进程预热 24 帧、采 100 帧。均为 1280 × 720 离屏同步读数，分别运行，不与实窗帧预算混算。

```powershell
python -B -X utf8 bench/engines/taa_mixed.py $mixed --programs $oldMix $newMix
python -B -X utf8 bench/engines/moving_panels.py $baseline --programs $oldLib
python -B -X utf8 bench/engines/moving_panels.py $pair --programs $oldLib $newLib --baseline $baseline/samples.jsonl
```

[三块网格](../crates/xgc-render/src/shadow/panels.rs)按 128、256、512 段各自生成，材质、位置和旋转各自独立。四级方向光阴影每级 1024²。每帧从更新到提交，再等待设备，GPU 区间从首个通道开始算至最后一个结束。求盒计时还包含分组、实例与投射体打包。回读在计时外，只核对第 23、73、123 帧的覆盖和整图摘要。各轮中位数和 P99 分开统计。用 `python -B -X utf8 bench/engines/test_grid.py` 重放[原始记录](evidence/rigid-motion)。

同批正式实窗沿用[网格索引与跨区天空](#网格索引与跨区天空)的三档和三种布局，每档交替五对，候选另测 6,000 帧。这里的 `grid-kt` 为前一批实窗程序，`grid-kx` 为缓存局部盒后的实窗程序。另做一次独立 `Measure`，用相同程序和新目录依次运行以下三组。检查同一设备、场景、绘制次数、线程和所有回读摘要，保留首组。

```powershell
python -B -X utf8 bench/engines/stability.py $confirm $oldGrid $grid --count 100000 --frames 600
$env:XGC_GRID_LAYOUT = 'terraces'
python -B -X utf8 bench/engines/window_shadows.py $steps $oldGrid $grid --count 24336 --identical --surface $coast --surface-all
$env:XGC_GRID_LAYOUT = 'interleaved'
python -B -X utf8 bench/engines/window_shadows.py $alternate $oldGrid $grid --count 24336 --identical --surface $coast --surface-all
Remove-Item Env:XGC_GRID_LAYOUT
```

### 网格遍历与移动遮挡

从 `xgc/` 执行，输出路径使用本树未占用的绝对路径。程序放在不同文件名下。先在 `Cpu` 锁内按 `--release --locked --offline` 分别编译 `xgc-player --example grid_bench`、`xgc-render --lib` 和 `xgc-render --test mixed_motion --test taa` 的测试程序。用 Cargo `--message-format json` 的 `executable` 定位并保存摘要。下列命令分组使用[同机锁](../../tools/README.md#同机验证互斥)，每条检查退出码。

**性能采集用 Measure。** `$lib` 是包含[球面遍历实验](../crates/xgc-render/src/mesh/tiles.rs)的库测试程序。同一份程序依次试五种遍历，五轮中每种都在每个顺序位置运行一次。每组 8,192 个独立旋转和平移的球体，预热 12 帧、实测 40 帧，1280 × 720 离屏，四级 1024² 阴影。每帧等设备，计时使用六个 GPU 通道的最早起点和最晚终点，另报阴影时长之和与主通道。第 11、31、51 帧在通道外读回。拓扑测试对全部有向三角形排序比较，包含重复项、退化三角形和 UV 接缝。

```powershell
& $lib sphere_traversal_keeps_every_oriented_triangle_and_seam --test-threads=1
python -B -X utf8 bench/engines/tile_order.py $table --capture $tiles --program $lib
$env:XGC_GRID_LAYOUT = 'interleaved'
$coast = 'crates/xgc-render/examples/coast'
python -B -X utf8 bench/engines/coast_trace.py $base --count 32768 --programs $oldGrid --surface $coast --packing --thread --device
python -B -X utf8 bench/engines/coast_trace.py $tasks --count 32768 --programs $instrumented --surface $coast --task-clock --device
python -B -X utf8 bench/engines/coast_trace.py $tasks/profile.jsonl --neighbors
python -B -X utf8 bench/engines/coast_trace.py $paired --count 32768 --programs $oldGrid $grid --surface $coast --packing --thread --device
Remove-Item Env:XGC_GRID_LAYOUT
python -B -X utf8 bench/engines/taa_mixed.py $mixed --programs $oldMix $newMix
```

`$oldGrid` 为上轮 `grid-kx`，`$instrumented` 只加线程计数，`$grid` 含全部候选改动。`--task-clock` 在 Windows 上同时启用 `--packing --thread`，对刚体分组任务各取两次执行线程的累计读数。先按进程、线程号和任务起点检查预热和计时帧，再按帧号对齐调用线程及 GPU。任务耗时相加会重复计算重叠部分，最忙线程取该帧各线程任务耗时之和的最大值。周期、系统时间、通道跨度和整帧间隔分别解释。正式实窗复测按[三档和混合布局](#网格索引与跨区天空)的流程，关闭所有诊断记录。

**画面采集用 Window。** 同一份[蓝墙和斜边测试](../crates/xgc-render/tests/taa.rs)分别链接改前和改后的渲染器。每版使用不同的空目录名和记录文件。保留测试输出中 `WALL ` 后的 JSON，依次是显露样本数、红通道绝对差超过 1 的数量、峰值和差值总和。改前应仅在慢速显露的断言失败，改后须全部通过。

```powershell
$env:XGC_TAA_MOTION = $edges
& $taa --test-threads=1 --nocapture
Remove-Item Env:XGC_TAA_MOTION
python -B -X utf8 bench/engines/taa_edges.py $edgeLog --capture $edges
python -B -X utf8 bench/engines/taa_exposure.py $edgeLog $groups --capture $edges
```

[斜边统计](engines/taa_exposure.py)按原始 RGBA 摘要核对 8×8 参考、同抖动零历史图和解析图。从第 8 帧开始，在运动区只数上帧有覆盖、本帧全黑的参考像素。用两帧 Halton 抖动差求上帧采样的四个邻点，按其中是否有前景分组。此处前景由零历史图非黑判定，仅适用于这个固定相机和黑底的场景。用 `python -B -X utf8 bench/engines/test_grid.py` 重算[存档](evidence/sphere-history)并验证分组颜色总和与斜边误差一致。

同深度条带的内部区域与外轮廓分开验。按[刚体运动测试](#刚体运动与驻留边界)取得两组原图和记录，再运行 `python -B -X utf8 bench/engines/rigid_motion.py $before $after --corners $oldImages $newImages $out`。每行先记帧号、扣除位移的 x 和 y，再按顺序记零历史、旧版、新版及同帧静止条带四组三通道值。上下两排相差 52 像素，先核对零历史颜色对齐，再按当前像素是否为黑色分组。静止历史衡量运动一致性，不能充当超采样参考。

### 阴影筛选与形变运动

保留同一输入的四份 Release 可执行文件。下文 `grid-la` 来自 `9f43c49`，`grid-lc` 在此基础上只给级联判空和压实加计时，`grid-le` 加入父盒掩码和形变历史，`grid-lf` 再修正形变内静止表面的运动标记。常规实窗比较 la 和 lf，计时分段比较 lc 和 le。按[网格遍历与移动遮挡](#网格遍历与移动遮挡)准备设备、窗口、锁和全新输出路径，先用 `$lc` 单独采一次，再做交替五轮。以下在 `xgc/` 下执行，`$out` 指向本轮空目录，`$lc`、`$le` 为对应程序的绝对路径。

```powershell
$env:XGC_GRID_LAYOUT = 'interleaved'
python -B -X utf8 bench/engines/coast_trace.py "$out/le-index" --programs $lc $le --count 32768 --surface crates/xgc-render/examples/coast --packing --device --thread
python -B -X utf8 -c "import sys,pathlib; sys.path.insert(0,'bench/engines'); import rigid_packing; rigid_packing.report_cascades(pathlib.Path(sys.argv[1]))" "$out/le-index/profile.jsonl"
$env:XGC_GRID_LAYOUT = $null
```

每帧 `packing.cascades` 有四行。依次为剔除项数、需压实的连续区间数、写入字节、进入筛选、筛完、编码完、发完写入请求。后四项是从目标阶段起点计的纳秒，设备执行时间看 GPU 时间戳。沿用顺序索引时区间、字节和后两段耗时均为零。[校验器](engines/rigid_packing.py)检查每级时序、总剔除数和逐轮工作量，剔除预热后按整帧是否超过 1/60 秒分组。正式长测不要打开分段计时。

形变对照用 16 个上下反向移动的网格和 32 个等价刚体。分别读回两份零历史和两份默认历史的 RGBA8，逐帧核对覆盖、指纹和上下两处 58 × 28 内部误差。基线需保留采集测试，使用修正前的运动通道，此时最后的历史断言应失败。对照和候选用不同的目录。候选另跑 `independent_weights_and_transforms_share_one_model`，覆盖两个运动相位、同权重平移和回到模型默认值。

```powershell
$env:XGC_MORPH_MOTION = "$out/lf-morph"
cargo test --locked --release -p xgc-render --lib moving_morph_targets_track_previous_shape -- --test-threads=1
Remove-Item Env:XGC_MORPH_MOTION
python -B -X utf8 bench/engines/morph_motion.py "$out/lf-morph.jsonl" --capture "$out/lf-morph" --reference "$out/lc-morph.jsonl"
$env:XGC_RIGID_MOTION = "$out/lf-bars"
cargo test --locked --release -p xgc-render --test rigid_motion -- --test-threads=1
Remove-Item Env:XGC_RIGID_MOTION
python -B -X utf8 bench/engines/rigid_motion.py "$out/lf-bars.jsonl" --capture "$out/lf-bars"
python -B -X utf8 bench/engines/motion_silhouette.py "$out/lf-rim.jsonl" --capture "$out/lf-bars" "$out/lf-bars.jsonl"
```

采集图像分析时用带 NumPy 的 Python。轮廓参考另渲 1024 × 1024 无抖动图，取 128 × 128 画面对应的每格 8 × 8 子样本。移动及静止两排分别取 36 行，四列预期覆盖为 0、48、16、0。跳过前 8 帧，按显示空间 RGB 计算平均绝对误差、残差的帧间绝对差、对齐静止图的绝对差和峰值。参考适用于这组平面纯色条带，无法评价复杂光照的物理准确性。

### 骨骼运动与顶点历史

从 `xgc/` 执行。[逐帧对照](../crates/xgc-render/src/taa/motion/tests.rs)在同一 128 × 128 视口设置下比较两组相同的几何。16 个双段模型各有两段，分别按 3∶1 和 1∶3 混合两根反向移动的骨骼，逆绑定平移为 ±4。参考为 32 个独立刚体。为排除输入差异，先验证历史权重为零的两组逐帧相同，再比较启用 TAA 的画面。混合组叠加交替变化的形变目标。另测错相、部分暂停、整物体平移和同一批次 GPU 与 CPU 双向切换。最后切换阴影并改变形变权重，复用同一视口绘制的六帧 HDR 都与重新建立缓存的绘制逐字节比较。

用 Cpu 锁分别在基线和候选版本执行 `cargo test --release --locked -p xgc-render --lib --no-run --message-format json`，按 `compiler-artifact` 的 `executable` 保存两个不同文件名的程序。首次比较的基线由 `f15bab7` 加本轮测试组成，运行路径保持原样。第二次比较仅在第一版上增加颜色通道对已上传形变的复用。短程回读用 Window 锁，以下各项输出目录都必须是新路径。变量 `$before`、`$after` 指向各自程序，`$out` 为输出根目录。

```powershell
$env:XGC_SKIN_MOTION = "$out/skin"
& $after gpu_skin_tracks_independent_joints --test-threads=1
Remove-Item Env:XGC_SKIN_MOTION
$env:XGC_COMBINED_MOTION = "$out/combined"
& $after cpu_skin_tracks_morph_and_joints --test-threads=1
Remove-Item Env:XGC_COMBINED_MOTION
& $after skeleton_slots_survive_cpu_gpu_transitions --test-threads=1
& $after color_and_shadow_share_only_the_current_deformation --test-threads=1
python -B -X utf8 bench/engines/morph_motion.py "$out/skin.jsonl" --capture "$out/skin"
python -B -X utf8 bench/engines/morph_motion.py "$out/combined.jsonl" --capture "$out/combined" --reference "$out/skin.jsonl"
```

[压力场景](../crates/xgc-render/src/taa/motion/tests/load.rs)用 64 个独立相位的管状网格，每个 4,096 顶点、24,192 索引。分别测单个形变目标和 64 关节的蒙皮。1280 × 720，单采样，四级 512 阴影，开启 TAA。每进程预热 24 帧，每帧更新世界、渲染并等待设备完成，连续取 100 帧。骨骼更新含 RON 序列化。记录逐帧累计时刻、投射绘制次数与 GPU 各通道时间戳，另对末帧 HDR 和显示结果取摘要。预期的计时缺失、输入或绘制量变化时复查整组。同步离屏时间包含等待，不能代替实窗 P99。

```powershell
# Measure 独占下先单版采样，再按 AB、BA、AB、BA、AB 交替。
python -B -X utf8 bench/engines/actor_motion.py "$out/base" --programs $before
python -B -X utf8 bench/engines/actor_motion.py "$out/pair" --programs $before $after
# 已存证据仅重算，用 Cpu 锁。
python -B -X utf8 bench/engines/actor_motion.py bench/evidence/skin-history/lk-pair.jsonl
python -B -X utf8 bench/engines/actor_motion.py bench/evidence/skin-history/ll-pair.jsonl
python -B -X utf8 bench/engines/actor_motion.py bench/evidence/skin-history/lm-pair.jsonl
python -B -X utf8 bench/engines/actor_motion.py bench/evidence/skin-history/ln-pair.jsonl
```

第三组基线是 `c9ba54f`，只改按网格保存的骨骼要求。每帧必须恰好投射 256 次，逐轮保留更新和提交两个区间，便于区分姿态写入与渲染耗时。核对程序的负例各删去一次投射或一次 GPU 时间戳。

末组把最初和最终程序直接比较，使用 `--programs $after $before` 换序起跑。两边的 HDR 和投射量应相同。纯形变的末帧显示必须完全一致。蒙皮开启历史修正会改变显示，应分别与该程序在前一组的结果比对，并另看 96 帧刚体对照。

### 角色服装与顶点打包

从 `xgc/` 执行，锁和隔离方式同上一节。先用 Cpu 锁构建 `cargo build --release --locked -p xgc-player --example grid_bench`，将不同提交各自的程序复制到不同文件名。下例中的 `$a`、`$b` 是这两个实窗程序，`$x`、`$y` 是对应的渲染库测试程序。各输出路径须不存在。以下计时用 Measure 锁，只在本树临时目录内展开角色资产。

```powershell
python -B -X utf8 bench/engines/actor_motion.py "$out/stages" --trace --programs $x $y
python -B -X utf8 bench/engines/actor_motion.py "$out/total" --programs $x $y
python -B -X utf8 bench/engines/patrol_window.py "$out/patrol16" --actors 16 --programs $a $b
python -B -X utf8 bench/engines/patrol_window.py "$out/patrol64" --actors 64 --programs $a $b
```

诊断进程在渲染库测试内记录投射体准备、形变累加、法线归一和位置、法线两条流的打包及队列写入，单位 ns。每帧形变 64 次、262,144 顶点，纯 GPU 蒙皮这些计数为零。CPU 时间戳为更新起点起算，投射准备包含这些子步骤，不能重复累加。关闭诊断另测同步整帧。

[角色生成器](engines/patrol_asset.py)写出两份 GLB。两套巡检服分别有 3,916 和 4,252 个顶点，7,660 和 8,316 个三角形，均有 15 个关节、逆绑定、法线、基色贴图、观察和示意两段旋转剪辑、一个服装形变目标。通过模型缓存读入。独立相位与播放速度驱动每个角色的 `Animator`，按 0、1/4、全部三档比例叠加形变权重。[实窗](../crates/xgc-player/examples/grid_bench/patrol.rs)沿用原选卡和交换链，固定单线程、1280 × 720、Vulkan 立即呈现、单采样 TAA、四级 1024² 实时阴影，另加接影地面。预热 24 帧，记录更新、取帧、绘制、呈现和事件泵后的累计时刻，采样后再取连续四帧的显示与线性颜色。此处不含脚本、物理或 AI。每行时间从该帧更新前到事件泵结束，超期按精确的 1/60 秒判定。

法线诊断与等价优化分开运行。下例用 `$b` 表示修复前程序、`$c` 表示修复后程序。普通模式严格比较相同帧号的两版交换链和线性颜色。`--neutral` 将两套 GLB 的目标位置与法线增量清零，保留有效权重和 CPU 路径。每帧以同程序纯 GPU 蒙皮为参考，记录 RGB 不同像素数、绝对误差总和与最大通道差。`--shading` 仅用于有意改变着色的成对测试，仍要求纯蒙皮跨版本一致、每种服装同版五轮一致，实际服装三档可区分。

```powershell
python -B -X utf8 bench/engines/patrol_window.py "$out/before" --neutral --actors 16 --programs $b
python -B -X utf8 bench/engines/patrol_window.py "$out/after" --neutral --actors 16 --programs $c
python -B -X utf8 bench/engines/patrol_window.py "$out/actors64" --shading --actors 64 --programs $b $c
python -B -X utf8 bench/engines/patrol_window.py "$out/actors16" --shading --actors 16 --programs $c $b
python -B -X utf8 bench/engines/patrol_window.py "$out/steady" --actors 64 --frames 600 --programs $c
```

核验[留存记录](evidence/patrol/)只需 Cpu 锁。将对应的 JSONL 作为脚本唯一参数即可重算每轮数据，也可运行 `python -B -X utf8 bench/engines/test_grid.py` 核对版本和参考画面。每个进程的显示与线性颜色只在采样结束后读回四帧。两套巡检服采用上身骨骼动画，未覆盖人脸、动态布料和完整角色行为。

### 姿态包围与线程计时

沿用上一节的 Release 构建、采样和互斥规则。Windows 的渲染库测试与播放器共用[主线程时钟](../tests/support/thread_time.rs)。以下为测量与只读复核。前两条使用 Measure，最后一条使用 Cpu。

```powershell
python -B -X utf8 bench/engines/actor_motion.py "$out/phases" --trace --cycles --programs $x $y
python -B -X utf8 bench/engines/actor_motion.py "$out/frames" --programs $y $x
python -B -X utf8 bench/engines/actor_motion.py bench/evidence/pose-bounds/ls-before.jsonl --cycles
```

每帧在更新前后、绘制列表完成、阴影开始、场景包围输入完成、场景包围完成、阴影提交、渲染返回与等待设备结束时记录调用线程累计周期和内核、用户时间。整轮报告各段墙钟与周期中位数，内核与用户时间按轮累计。系统记账可能跨多帧，不能按单帧推算被抢占的时长。阴影开始至完成输入还包含少量通道准备，输入耗时本身由 `inputs_ns` 标记。正式比较关闭诊断，保留设备时间戳和末帧读回。

### 模型剪辑与相同姿态的接影

从 `xgc/` 运行。用有相同[升降平台测试](../crates/xgc-render/src/glb/animation/lift.rs)的两个 Release 渲染库测试程序。Window 锁下把 `$exe`、`$dir` 分别换成对应程序和未创建的输出目录。旧版最后应只因接影像素不同而失败，新版须通过。关闭阴影后的逐帧图像、场景骨骼投影与设备必须跨版本相同。单帧只读回 320 × 180 RGBA，不把图像读回算作性能测量。

```powershell
$env:XGC_LIFT_FRAMES = $dir
& $exe animated_platform_receives_the_same_shadow_as_explicit_pose --nocapture --test-threads=1
Remove-Item Env:XGC_LIFT_FRAMES
python -B -X utf8 bench/engines/lift_shadow.py "$dir.jsonl" --capture $dir --program $exe
```

用 Cpu 锁复核留存的基线与最终结果。第一条报告不同帧数、累计不同像素数和 RGB 通道绝对差总和。第二条覆盖取景、空剪辑和主次模型的剪辑不同时的级联拟合。

```powershell
python -B -X utf8 bench/engines/lift_shadow.py bench/evidence/pose-bounds/lv-lift.jsonl --before bench/evidence/pose-bounds/lured-lift.jsonl
& $exe animation_pose_matches_framing inactive_animator_keeps_unposed_bounds shadow_bounds_sample_the_primary_clip --test-threads=1
```

### 角色优化后的动态实窗对照

把上一批全档程序与本次程序分别记作 `$old`、`$new`。自 `xgc/` 在 Measure 锁下依次执行，使用全新输出目录。单模型程序不设置场景布局。第一档不传线程参数。短测逐轮反转启动顺序，混合长测也必须单独核对回读。

```powershell
python -B -X utf8 bench/engines/stability.py "$out/grid-100000" $old $new --count 100000
foreach ($n in 175000, 200000) {
    python -B -X utf8 bench/engines/stability.py "$out/grid-$n" $old $new --count $n --threads 8
}
$env:XGC_GRID_LAYOUT = 'interleaved'
foreach ($n in 24336, 32768) {
    python -B -X utf8 bench/engines/window_shadows.py "$out/interleaved-$n" $old $new --identical --rounds 5 --surface-all --count $n --surface crates/xgc-render/examples/coast
    python -B -X utf8 bench/engines/window_shadows.py "$out/interleaved-$n-long" $new --identical --long --count $n --surface crates/xgc-render/examples/coast
}
Remove-Item Env:XGC_GRID_LAYOUT
```

Cpu 锁下用 `python -B -X utf8 bench/engines/test_grid.py` 复核[本轮证据](evidence/pose-bounds/)，其中 `grid-lf` 和 `grid-lv` 对应上面的旧程序和新程序。

复查 32,768 体尖峰时在另一次 Measure 中调换短测首发顺序，完整保存分段。GPU 区间仅在短测开启。长测另起进程，输出 `profile.jsonl`。保持无诊断正式样本和跨进程比较的失败记录。

```powershell
$env:XGC_GRID_LAYOUT = 'interleaved'
python -B -X utf8 bench/engines/coast_trace.py "$out/device" --programs $new $old --device --thread --shadows --count 32768 --surface crates/xgc-render/examples/coast
python -B -X utf8 bench/engines/coast_trace.py "$out/thread" --programs $new --long --thread --shadows --count 32768 --surface crates/xgc-render/examples/coast
Remove-Item Env:XGC_GRID_LAYOUT
```

## 多模型刚体的局部范围和显示转换

[采集与核对](engines/rigid_extents.py)用同一个渲染库 Release 测试入口。先保存原构建的测试程序，再用相同工具链和配置构建候选。都放在本机临时目录，名字须不同。两者分别由 `cargo test --manifest-path xgc/Cargo.toml --release --locked -p xgc-render --lib --no-run --message-format json` 输出里带 `executable` 的库目标确定。下列采集在仓库根按 [Measure](../../tools/README.md#同机验证互斥) 单独运行，目录须为新路径。将 `$run` 指向两份测试程序和两份同版 `grid_bench` 的目录。

```powershell
python -B -X utf8 xgc/bench/engines/rigid_extents.py "$run/original" --programs "$run/shape-lw.exe"
python -B -X utf8 xgc/bench/engines/rigid_extents.py "$run/pairs" --programs "$run/shape-lw.exe" "$run/shape-lx.exe"
$env:XGC_GRID_LAYOUT = 'interleaved'
python -B -X utf8 xgc/bench/engines/coast_trace.py "$run/profile" --programs "$run/grid-lv.exe" "$run/grid-lx.exe" --count 32768 --task-clock --device --surface xgc/crates/xgc-render/examples/coast
```

独立试验为 32,769 个持续旋转的实例，每个模型 10,923 个，按 8 个一组，包含三个不足一组的尾段。两档线程分别跑居中和偏心模型。每档预热 24 帧、计 100 帧，从紧邻打包调用的两次采样求时长。八线程的调用线程周期不代表工作线程总消耗。末帧独立变换八角检查 4,098 个组盒和整个场景，再对照主通道、投射体和组盒字节。仅传入已存的 [逐帧文件](evidence/rigid-extents/lx-cpu.jsonl) 可离线复核。实窗另测分组工作线程周期和墙钟，正式 P99 关闭所有探针。

[海岸回读](engines/coast_probe.py)的 `--srgb` 接受同适配器两种输出格式的灰阶记录。在有原始文件的采集目录中，用与同一帧绑定的 HDR 和 RGBA 摘要重建画面，列出超白通道数、重建摘要与各通道差异。仅用于单位曝光、关闭色调曲线和光晕的这组采集。任一通道不符或长短回放不同仍判失败。

同一台 Windows 机器、同一块卡。先按上面步骤取 `$run/profile`，保留实窗 `grid-lx.exe` 及其对应的测试程序。以下第一组生成灰阶记录，第二组与实窗短测比对。先在仓库根设置 `$env:XGC_GRID_LAYOUT = 'interleaved'`。两次采集都按 Measure 串行执行。

```powershell
$lines = & "$run/shape-lx.exe" half_float_to_srgb_preserves_order_and_reports_device_thresholds --nocapture --test-threads=1
if ($LASTEXITCODE) { throw '灰阶测试失败' }
$tables = @($lines | Where-Object { $_ -match 'XGC_SRGB ' } | ForEach-Object { ($_ -split 'XGC_SRGB ')[1] })
if ($tables.Count -ne 2) { throw '未取得两种输出格式' }
[IO.File]::WriteAllLines("$run/srgb.jsonl", [string[]]$tables)
python -B -X utf8 xgc/bench/engines/coast_probe.py "$run/readback" "$run/profile/samples.jsonl" --exe "$run/grid-lx.exe" --surface xgc/crates/xgc-render/examples/coast --key 1024-0 --runs 100/8 6000/8 --srgb "$run/srgb.jsonl"
if ($LASTEXITCODE) { throw '回读不一致' }
```

第二个参数也可用同两程序、同海岸材质、同物体数量的五轮无探针短测文件。仅离线复核既有分组计时可执行 `python -B -X utf8 xgc/bench/engines/coast_trace.py xgc/bench/evidence/rigid-extents/lx-task.jsonl --task-clock --device`。不随仓库提交测试程序、原始图像或生成的工程。

## 检查四级投射范围的访问次数与同相位耗时

[逐组复核](engines/cascade_spans.py)使用海岸 32,768 体交错实窗 1024² 第 0 相位。输入是当帧四组光照矩阵和 32,769 个投射矩阵，含接影墙。先按网格八角独立求世界盒，再由正式分类器记录每一级判外和完全包含的位。离线回放只改变大段大小，32 项中段和 8 项小组不变。逐个模型比较叶级保留槽号、绘制范围和压实前的连续区间。出现任何差异都不能采用。访问次数不当作耗时。

```powershell
python -B -X utf8 xgc/bench/engines/cascade_spans.py xgc/bench/evidence/cascade-spans/mb-spans.jsonl xgc/bench/evidence/rigid-extents/lx-layers.jsonl
python -B -X utf8 xgc/bench/engines/rigid_packing.py xgc/bench/evidence/cascade-spans/mb-task.jsonl --device
```

第二条命令从 [实窗分段](engines/coast_trace.py) 的 `--packing --device` 或 `--task-clock --device` 记录复算。每轮预热 24 帧、采 100 帧，五轮间反转程序顺序。先校验各级每帧剔除数、区间数、上传量和前后 16 张回读对应的工作量。每个超期帧只配对同一程序、同一相位的其他轮按时帧。没有按时对照就不计入配对数，原始超期数仍保留。带 `--device` 时需要同时记录调用线程计数和 GPU 时间戳，逐对取差后再取中位数。只采 `--packing --device` 没有线程计数时去掉复算命令末尾的 `--device`。每个文件的百分比以首行第一份程序为分母，调换先发程序后要按名称重新对齐。

若保留了[多模型实窗回读](#多模型刚体的局部范围和显示转换)生成的原始数据，可在仓库根按 Cpu 锁采集分类记录。指定同一帧的原始路径前缀，程序查找 `.frame` 和 `.casters`，在运行 Rust 测试前后均对照摘要。要求 `$run` 下有本次实窗的 `readback` 目录，输出文件须为新路径。

```powershell
python -B -X utf8 xgc/bench/engines/cascade_spans.py "$run/spans.jsonl" "$run/readback/probe.jsonl" --capture "$run/readback/0-grid-lx-100-8/32768-1024-0"
```

档案中的 lx 使用 256 项分组，mb 仅改为 1,024 项，mc 另将偏心模型改为逐列比较端点乘积，mj 修复大尺寸分层读回。`mb-*` 是该批文件名的前缀，实际程序名和摘要以文件首行的 `binaries` 为准。独立打包沿用[局部范围计量](#多模型刚体的局部范围和显示转换)的正反两批，正式实窗选择 lx 与 mc，不开启诊断。每组在单独的新输出目录采集，交错布局取 32,768 和 24,336，连续平台及海岸各取 24,336。以下以交错大档为例，`$run` 下已有两版 Release 测试程序。测量结束后再用 Cpu 锁复核分区直方图。

```powershell
$env:XGC_GRID_LAYOUT='interleaved'
$surface='xgc/crates/xgc-render/examples/coast'
python -B -X utf8 xgc/bench/engines/window_shadows.py "$run/short" "$run/grid-lx.exe" "$run/grid-mc.exe" --identical --rounds 5 --surface-all --count 32768 --surface $surface
if ($LASTEXITCODE) { throw '交错短测失败' }
python -B -X utf8 xgc/bench/engines/window_shadows.py "$run/long" "$run/grid-mc.exe" --identical --long --count 32768 --surface $surface
if ($LASTEXITCODE) { throw '交错长测失败' }
Remove-Item Env:XGC_GRID_LAYOUT
python -B -X utf8 xgc/bench/engines/shadow_regions.py "$run/short/samples.jsonl" "$run/regions.jsonl" --frames "$run/short/1-grid-mc"
if ($LASTEXITCODE) { throw '区域核验失败' }
```

[证据测试](engines/test_grid.py)还需从首行校验程序摘要，检验两版所有轮的绘制与剔除量、16 张回读、长短测相位及区域统计。采样完成不代表逐轮 P99 达到 60 帧预算。

若长短测出现跨进程差异，先保留各自回读和严格失败。用同一程序给出差异所在的尺寸与相位，分进程重复短长两种运行。下面命令在仓库根执行，每次指定一个新的输出目录。在当前检出编译为 `grid-mj.exe`，与 `grid-mc.exe` 按前述五轮命令配对并把输出目录换成 `$run/readback-pair`。后者单独读取 4096² 会超出本机绑定上限。将以下 `512-0` 换成 `4096-0` 可复核另一组。

```powershell
$env:XGC_GRID_LAYOUT='interleaved'
python -B -X utf8 xgc/bench/engines/coast_probe.py "$run/diagnose-512" "$run/readback-pair/samples.jsonl" --exe "$run/grid-mj.exe" --surface xgc/crates/xgc-render/examples/coast --key 512-0 --layers --runs 100/8 6000/8
if ($LASTEXITCODE) { throw '逐层回读不一致' }
Remove-Item Env:XGC_GRID_LAYOUT
```

分层重放记录帧参数、主实例、投射矩阵、四层深度、线性 HDR 及材质与光照分量。重放只用于定位。即使未复现，原始差异仍计入未通过项。

## 项目材质管线复用

在仓库根按[同机验证互斥](../../tools/README.md#同机验证互斥)执行。分别在 `8b87210` 和本轮源码的独立检出中，用 Cpu 锁运行 `cargo build --manifest-path xgc/Cargo.toml --release --locked -p xgc-render --example surface_updates`。将各自的 Release 程序复制到本机新目录 `$run`，分别命名 `surface-na.exe` 和 `surface-nb.exe`。示例直接使用构建时的海岸工程，保留两棵源树。实测前比较两边的示例和海岸资产，程序摘要由脚本逐次核对。

先在改动前单独采集第一行测试，再用同样的 Measure 独占条件采集两批交替和连续保存。以下路径都在 `$run` 内且事先不存在。每一步检查退出码，失败保留原文件，换新目录重测。

```powershell
$probe = 'xgc/bench/engines/surface_variants.py'
$old = "$run/surface-na.exe"
$new = "$run/surface-nb.exe"
python -B -X utf8 $probe "$run/before.jsonl" --before $old
if ($LASTEXITCODE) { throw '基线失败' }
python -B -X utf8 $probe "$run/normal.jsonl" --programs $old $new --baseline surface-na --pairs 5
if ($LASTEXITCODE) { throw '正序失败' }
python -B -X utf8 $probe "$run/reverse.jsonl" --programs $new $old --baseline surface-na --pairs 5
if ($LASTEXITCODE) { throw '反序失败' }
python -B -X utf8 $probe "$run/saves" --stress $new
if ($LASTEXITCODE) { throw '连续保存失败' }
python -B -X utf8 $probe "$run/fresh" --stress $new --fresh
if ($LASTEXITCODE) { throw '第二组连续保存失败' }
```

只复核已存档数据时，在 Cpu 锁内运行 `python -B -X utf8 xgc/bench/engines/surface_variants.py xgc/bench/evidence/surface-variants --suite`。每种贴图边长、加载方式独立统计。每进程先预热、重复请求、改 UV 和一张基色图、写坏图片，再交替保存两版 WGSL 十次并写坏源码。首次切换需新建，后九次计入回访。取每对进程九次首帧中位数的相对变化，再取十对中位数。汇总 P95 取各侧 90 次回访排序后的第 86 项。连续保存另用 100 份不同源码，后台重复请求同一版本后提交坏文件，与同步程序逐步对照。第二组在海岸工程副本中改变岩石基色系数，再保存 100 份不同源码，逐帧核实两组图像不同。再次运行相同命令时两组都可能已被驱动缓存。

计时从调用重载开始，含重新读取工程、排队、设备等待、绘制和整张 256 × 128 基色图读回。后台模式还会反复核对等待期间的旧图。写文件、文件监视和系统上屏不在其中。驱动缓存未清空。

实窗使用 `e41fbba` 与 `130dcc3` 的 Release `grid_bench`，分别存成 `grid-mj.exe` 和 `grid-nb.exe`。同一 Measure 锁内按顺序执行，保持 `XGC_GRID_LAYOUT` 起始为空。命令中的 `$run` 沿用本机新目录。

```powershell
$a = "$run/grid-mj.exe"
$b = "$run/grid-nb.exe"
foreach ($n in 100000,175000,200000) {
    $flags = @()
    if ($n -ne 100000) { $flags = @('--threads','8') }
    python -B -X utf8 xgc/bench/engines/stability.py "$run/grid-$n" $a $b --count $n @flags
    if ($LASTEXITCODE) { throw "单模型 $n 未通过" }
}
$env:XGC_GRID_LAYOUT = 'interleaved'
$surface = 'xgc/crates/xgc-render/examples/coast'
foreach ($n in 24336,32768) {
    python -B -X utf8 xgc/bench/engines/window_shadows.py "$run/coast-$n" $a $b --identical --rounds 5 --surface-all --count $n --surface $surface
    if ($LASTEXITCODE) { throw "海岸 $n 短测失败" }
    python -B -X utf8 xgc/bench/engines/window_shadows.py "$run/coast-$n-long" $b --identical --long --count $n --surface $surface
    if ($LASTEXITCODE) { throw "海岸 $n 长测失败" }
}
Remove-Item Env:XGC_GRID_LAYOUT
```

在 Cpu 锁内对每一对 `samples.jsonl` 调用 [verify_replay](engines/coast_trace.py)。再按[分区统计命令](#检查四级投射范围的访问次数与同相位耗时)复核 `1-grid-nb`。对每张摘要不同的图，核对 `物体数-阴影尺寸-相位.rgba` 文件摘要后按 1280 像素行宽逐字节比较，保存从左上零起算的列、行、通道及两个字节值。[回归](engines/test_grid.py)要求原有严格校验能拒绝这些失败样本。

## 海岸同姿态回读

在仓库根使用[同机验证互斥](../../tools/README.md#同机验证互斥)。用 Cpu 构建 `cargo build --manifest-path xgc/Cargo.toml --release --locked -p xgc-player --example grid_bench`。将程序复制到本机新目录 `$run`，命名 `grid-ng.exe`。在 Window 下用 `cargo test --manifest-path xgc/Cargo.toml --release --locked -p xgc-render --lib schlick_reflectance_matches_double_precision -- --nocapture` 单独复验计算探针。检查输出含 `XGC_SCHLICK`，没有计算支持的设备会跳过。

在 Measure 独占下分别运行以下两档。各开一个 100 帧和一个 6,000 帧进程，预热 24 帧。保持四层 1024² 投影，每隔 120 帧让相机与全部动态物体回到相位 0 或 3。每次只替换一帧，下一帧沿原时间线运动。诊断改变运动和同步行为，程序禁止写帧时 CSV。常规计时启动器会清掉继承到的 `XGC_GRID_CHECKPOINTS`。

```powershell
$env:XGC_GRID_LAYOUT = 'interleaved'
$surface = 'xgc/crates/xgc-render/examples/coast'
$probe = 'xgc/bench/engines/coast_probe.py'
$ref = 'xgc/bench/evidence/surface-variants'
foreach ($n in 32768,24336) {
    $phase = if ($n -eq 32768) { 0 } else { 3 }
    python -B -X utf8 $probe "$run/phase-$n" "$ref/coast-$n.jsonl" --exe "$run/grid-ng.exe" --surface $surface --key "1024-$phase" --runs 100/8 6000/8 --layers --checkpoint-interval 120
    "物体 $n，进程退出码 $LASTEXITCODE"
}
Remove-Item Env:XGC_GRID_LAYOUT
```

每档的 `probe.jsonl` 保存完整相位序列。子目录的 `物体数-3.checkpoints` 按帧号指向内容去重的原始文件。文件名用 BLAKE3，记录另按文件实算 SHA-256。五个场景分量与 RGBA 来自同一帧。末项是正常截图阶段的同姿态回读，须与其独立保存的五个分量和窗口图完全一致。附加的九次分层重画来自另外的绘制。

在 Cpu 锁下执行 `python -B -X utf8 $probe "$run/phase-$n/probe.jsonl" "$ref/coast-$n.jsonl" --srgb xgc/bench/evidence/rigid-extents/lx-srgb.jsonl`。按设备和后端核对灰阶表，为每一对不同的 HDR 和窗口图列出帧号和重建错误。跨设备需要[独立测量本机转换表](../crates/xgc-render/src/renderer/hdr/transfer.rs)。用 [hdr_delta](engines/coast_probe.py) 比较首次和变化后的原始 HDR，RGBA 按 1280 像素行宽逐字节核对。首次和末次相同也要检查中途所有帧。

若 `repeat-hdr`、`repeat-rgba` 或其他差异出现，采集与离线核对都返回非零。先检查文件完整性，再保留失败以及全部发生变化的帧号。正式计时复用[项目材质管线复用](#项目材质管线复用)的海岸步骤，独立核验长短测，[回归脚本](engines/test_grid.py)检查已知失败和负例。

## 级联索引复用与同帧片元

从仓库根按[同机验证互斥](../../tools/README.md#同机验证互斥)执行。在各自干净源码副本按[同姿态回读](#海岸同姿态回读)的 Release 命令构建，将 `d6c154a` 和本次程序分别复制到新的本机目录 `$run`，命名 `grid-ng.exe` 和 `grid-nh.exe`。Window 下先跑 `cargo test --manifest-path xgc/Cargo.toml --release --locked -p xgc-render --lib only_identical_shadow_runs -- --nocapture`，确认实际跑到设备断言。

以下为 Measure 下的分段对照。先单独采旧程序，再交换两个程序的起始顺序，各跑五对。每个进程独立记录各级最后一次写入，含 24 帧预热。汇总只取后 100 帧。对照两端必须保持每帧各级投射量、区间数和画面一致。离线可用 [cascade_samples](engines/rigid_packing.py) 从每帧最后一列取总写入字节，从第 3、4 列取编码和上传纳秒数。每进程取中位数，按轮对齐后计算候选相对基线的变化，再取十对的中位数。

```powershell
$env:XGC_GRID_LAYOUT = 'interleaved'
$old = "$run/grid-ng.exe"
$new = "$run/grid-nh.exe"
$coast = 'xgc/crates/xgc-render/examples/coast'
$trace = 'xgc/bench/engines/coast_trace.py'
python -B -X utf8 $trace "$run/before" --programs $old --count 32768 --task-clock --device --surface $coast
if ($LASTEXITCODE) { throw '基线失败' }
python -B -X utf8 $trace "$run/normal" --programs $old $new --count 32768 --task-clock --device --surface $coast
if ($LASTEXITCODE) { throw '正序失败' }
python -B -X utf8 $trace "$run/reverse" --programs $new $old --count 32768 --task-clock --device --surface $coast
if ($LASTEXITCODE) { throw '反序失败' }
Remove-Item Env:XGC_GRID_LAYOUT
```

关闭探针后用[项目材质管线复用](#项目材质管线复用)中的实窗命令，把两程序变量改成 `$a = $old` 和 `$b = $new`，分区目录改成 `1-grid-nh`。独立回放按上节两档相位，用常规候选 `--runs 100/8 100/8 100/8 --layers`，省去 `--checkpoint-interval`。

额外片元附件仅用于本轮交错海岸、1280 × 720、单采样与一盏方向光。另取本次提交的独立源码副本，在其根目录用 `git apply --check xgc/bench/evidence/caster-reuse/fragment.patch` 检查，再用 `git apply xgc/bench/evidence/caster-reuse/fragment.patch` 应用，按相同方式构建 `grid-ni.exe`。只在该副本使用补丁，不将程序用于计时。按上节同姿态命令改用此程序和新输出目录，去掉 `--layers`。每个采样帧额外输出 `inputs` 和 `lighting`，按采集顺序写入 `fragments.txt`。在 Cpu 锁内运行上节的灰阶重建，另对两档分别执行以下命令。

```powershell
python -B -X utf8 xgc/bench/engines/coast_fragments.py "$run/phase-$n/probe.jsonl" "$run/fragments-$n.jsonl"
```

[脚本](engines/coast_fragments.py)按帧号绑定六个原始分量及两个附件，按内容去重，逐个 32 位字比较。前两项分别是插值属性和材质求值的 32 位摘要，相同摘要不能排除碰撞。其余四项依次为法线与光方向的非负点积、阴影可见性、直接光之前与输出前的蓝色浮点值。背光跳过阴影采样时可见性槽为零。蓝色变化另记坐标、线性半精度位型和显示字节。附件改变编译结果和同步，先核对常规程序的原始 HDR 和窗口摘要，再解释差异。

要拆开材质与视角，再在已应用 `fragment.patch` 的同一诊断副本中用 `git apply --check xgc/bench/evidence/caster-reuse/view.patch` 检查，通过后用 `git apply xgc/bench/evidence/caster-reuse/view.patch` 应用。另存为 `grid-nj.exe`，同参数采到新的空目录。此时六项依次为去掉视角点积后的材质摘要、片元到眼睛的单位向量三个分量、与最终法线的点积（下限 0.0001）、输出前蓝色。离线命令加 `--view`。两份程序独立调度，先比较对应 HDR 和窗口摘要，再按相同图像状态比较观测点，不能按两个进程的同一帧号配对。

单模型另对 100,000 和 175,000 两档补跑一次 `stability.py`，新目录中把程序顺序交换为 `$new $old`，默认线程和 `--threads 8` 分别不变。这样第二批长测运行旧版。两组各取五对，统一用候选除以原版再减一。独立重复的视线采样改用 `--runs 6000/8 --checkpoint-interval 60`，其他条件不变。每档采 102 次，保留各自帧号和出图次序。

## 法线与视线点积复验

从仓库根按[同机验证互斥](../../tools/README.md#同机验证互斥)执行。基线源为 `9b483be`，旧版 `d6c154a`。在 Cpu 锁下按[同姿态回读](#海岸同姿态回读)构建 Release，常规程序复制到新的本机目录 `$run`。先在无诊断的旧版编译 `grid-ng.exe`，再从基线源先后构建 `grid-nh.exe`、`grid-nk.exe`。独立重编基线可用两份干净的目标目录，保留两次不同的构建时间，禁止手改程序。归档的两份基线程序是在两次临时诊断之间对相同源码构建的。检查实测程序的内容摘要、PE 分段和差异字节位置，详见 [sections.jsonl](evidence/view-dot/sections.jsonl) 与 [headers.jsonl](evidence/view-dot/headers.jsonl)。

单模型在 Measure 下分两组各跑五轮，轮内顺序正反交替，各组最后只测末项的 6,000 帧。预热 24 帧，目标场景与切场对照全部测 500 帧。两次指令的对比均保持原版在中间，交换两份同源码程序。

```powershell
$exe = @("$run/grid-nk.exe", "$run/grid-ng.exe", "$run/grid-nh.exe")
Remove-Item Env:XGC_GRID_LAYOUT -ErrorAction SilentlyContinue
foreach ($tag in 'grid','back') {
    if ($tag -eq 'back') { [array]::Reverse($exe) }
    foreach ($n in 100000,175000) {
        $threads = @()
        if ($n -eq 175000) { $threads = @('--threads','8') }
        python -B -X utf8 xgc/bench/engines/stability.py "$run/$tag-$n" @exe --frames 500 --count $n @threads
        if ($LASTEXITCODE) { throw "对照失败 $tag $n" }
    }
}
```

实窗片元只用于检查画面。另取基线源副本，使用[本轮补丁](evidence/view-dot/fragment.patch)，先用 `git apply --check` 验证再用 `git apply` 应用。构建后单独保存为 `grid-nl.exe`。投影、海岸材质、相位和尺寸沿用[上轮](#级联索引复用与同帧片元)，仅用于单采样、1280 × 720 的交错海岸。每次片元计算都让两个整型附件与主颜色同时接受深度测试。第一个存法线三个分量和视角点积，第二个存片元记录槽号和蓝色输出。三个已知位置的片元按执行顺序申请储存槽，主颜色最终对应哪个槽由同一次绘制留下的编号决定。零值、溢出、坐标错位、法线、点积或蓝色与附件不一致都拒收。三个位置共享 256 个槽。

```powershell
$env:XGC_GRID_LAYOUT = 'interleaved'
foreach ($n in 32768,24336) {
    $phase = if ($n -eq 32768) { 0 } else { 3 }
    python -B -X utf8 xgc/bench/engines/coast_probe.py "$run/dot-$n" "xgc/bench/evidence/surface-variants/coast-$n.jsonl" --exe "$run/grid-nl.exe" --surface xgc/crates/xgc-render/examples/coast --key "1024-$phase" --runs 100/8 6000/8 --checkpoint-interval 60
    "采集 $n 退出码 $LASTEXITCODE"
}
Remove-Item Env:XGC_GRID_LAYOUT
```

采集或离线比较出现差异时保持非零退出码，核对每个进程的 `probe.jsonl` 和原始文件完整性，记录变化的帧号。在 Cpu 锁内对每档执行 `python -B -X utf8 xgc/bench/engines/coast_dot.py "$run/dot-$n/probe.jsonl" "$run/dot-$n.jsonl"`。同一绘制的三个观察点用有理数复算。枚举首项先舍入、第二项与第三项分别选择独立乘法舍入（r）或与当前和融合（f）的 24 种顺序。`ideal` 是三个乘积精确相加后取最近偶数单精度并应用 0.0001 下限的结果。多个顺序可产生同一位型，匹配不能证明驱动使用了某条指令。

整幅图还要使用上轮的 `grid-nj` 同姿态视线采样。在 Cpu 锁下运行 `rustc --edition 2021 -D warnings -O xgc/bench/engines/view_dot.rs -o "$run/view-dot.exe"`。按帧参数、实例、投射体和深度摘要对齐，核对视线附件在该采样序列中唯一。把两份各 1280 × 720 × 16 字节的 `.inputs` 路径依次传给 `& "$run/view-dot.exe" $normal $view`。新诊断给出法线和实际点积，上轮附件提供视线的三个浮点分量。输出为方法名、有效像素数、与实际点积逐位相同的数量、最接近双精度参考的数量、最大绝对误差及均方根误差。只在支持的相同硬件和相位组合上比较，跨进程数据和同绘制观察点分别报告。第三个可选参数是上轮 `grid-nj` 的 `.lighting`，用于复算当时观察到的每一种点积结果。

**验证改动。** 在新代码上按相同方式分别构建无附件的 `grid-nm.exe` 和带本轮补丁的 `grid-nn.exe`。后者复用上述片元命令与全图校验，更换程序名与输出目录。另在 Window 锁下两次执行 `cargo test --manifest-path xgc/Cargo.toml --release --locked -p xgc-render --lib instanced::fresnel:: -- --test-threads=1 --nocapture`，确认日志里有 `XGC_VIEW_COSINE` 和 `XGC_SCHLICK`。视角样本的首三项取自观察点，其余 65,536 项为按角度生成的向量，结果数组依次对应生产函数和内置点积。以 GPU 实际参与计算的输入复算双精度参考。

以下实窗只用常规程序。光照公式变化可同时影响有阴影与无阴影输出。按轮交替两个程序，每个程序独立对照自身的 4096 参考，保留五轮内全部 16 张回读的严格一致性。跨程序另用 [differences](engines/coast_trace.py) 逐张列出每个变化通道的坐标与原值。按 [verify_replay](engines/coast_trace.py) 另验同程序长短测，任何差异都要保留并单报。

```powershell
$env:XGC_GRID_LAYOUT = 'interleaved'
@'
import sys
from pathlib import Path
sys.path.insert(0, 'xgc/bench/engines')
import window_shadows as w
root = Path(sys.argv[1])
a, b = root/'grid-nh.exe', root/'grid-nm.exe'
surface = Path('xgc/crates/xgc-render/examples/coast')
for n in (32768, 24336):
    folder = root/f'mixed-{n}'
    w.paired_lighting(folder, a, b, n, surface)
    w.measure(folder/'long', [b], n, True, 1, surface, long_run=True)
'@ | python -B -X utf8 - $run
if ($LASTEXITCODE) { throw '海岸实窗失败' }
Remove-Item Env:XGC_GRID_LAYOUT
```

另起一组，先跑 24,336 体，再跑 32,768 体。把上段的 `mixed-` 改成 `invert-`，调用改为 `w.paired_lighting(folder, b, a, n, surface)` 和 `w.measure(folder/'long', [a], n, True, 1, surface, long_run=True)`。合计十对，配对时始终用新程序相对旧程序的变化。两组分别以同侧短测复核长测，不改动早期短测基准。用 [shadow_regions](engines/shadow_regions.py) 的 `capture` 和 `verify` 核对投影内外误差。

常规候选的单模型保留三档，按前述 `stability.py` 的方法改用新目录和程序数组 `@("$run/grid-nh.exe", "$run/grid-nm.exe")`，只跑第一组。参数去掉 `--frames 500`，使用常规 100 帧，追加 200,000 体的 8 线程档位。

在 Measure 下对常规程序重复上面的同姿态采集。将命令的短测参考改为 `"$run/mixed-$n/grid-nm/samples.jsonl"`。单程序短测只允许相同程序名和摘要、相同设备与材质、完整五轮或更多轮的结果。第一次保持 `--runs 100/8 6000/8 --checkpoint-interval 60`，两次之间插入一次基线 `grid-nh.exe` 的 `--runs 6000/8 --checkpoint-interval 60`，对应短测目录改为 `grid-nh`。第二次对 `grid-nm.exe` 在新目录用 `--runs 6000/8 --checkpoint-interval 120`。本次采集时脚本仅接受多程序对照，先与历史参考比较，增加单程序核验后用同一批采集文件离线重跑。按[同姿态回读](#海岸同姿态回读)重建显示字节。每次采集均核对帧参数、实例、阴影投射体、深度、HDR 和窗口颜色，并检查不同相位的全部画面。历史图与新版差异单独保存。

## 延后获取窗口图像

[实测和取舍](../../Docs/决策记录.md#游戏帧与取图顺序) · [逐帧记录](evidence/prepared-frame/) · [调用约定](../docs/modules/渲染管线.md#游戏帧与取图顺序)

把 `61e65f2` 与当前提交的 Release `grid_bench` 分别留存为 `grid-nm.exe`、`grid-no.exe`，核对各记录首行的二进制摘要。以下在仓库根运行，`$dir` 指向新建的测量目录，`$a` 和 `$b` 为两份程序路径。先按同机互斥规则取 Measure。只在独立诊断进程打开时间戳和线程计数。

```powershell
$eng = 'xgc/bench/engines'
$surface = 'xgc/crates/xgc-render/examples/coast'
$env:XGC_GRID_LAYOUT = 'interleaved'
foreach ($n in 32768,24336) {
    python -B -X utf8 "$eng/coast_trace.py" "$dir/trace-$n" --programs $a $b --device --task-clock --count $n --surface $surface
    python -B -X utf8 "$eng/window_shadows.py" "$dir/pair-$n" $a $b --count $n --surface $surface --identical --surface-all
    python -B -X utf8 "$eng/window_shadows.py" "$dir/after-$n" $b --count $n --surface $surface --identical --long
}
foreach ($n in 24336,32768) {
    python -B -X utf8 "$eng/window_shadows.py" "$dir/reverse-$n" $b $a --count $n --surface $surface --identical --surface-all
    python -B -X utf8 "$eng/window_shadows.py" "$dir/before-$n" $a --count $n --surface $surface --identical --long
    python -B -X utf8 "$eng/coast_trace.py" "$dir/after-$n/samples.jsonl" --reference "$dir/pair-$n/samples.jsonl"
    python -B -X utf8 "$eng/coast_trace.py" "$dir/before-$n/samples.jsonl" --reference "$dir/reverse-$n/samples.jsonl"
}
python -B -X utf8 "$eng/coast_probe.py" "$dir/pose-32768" "$dir/pair-32768/samples.jsonl" --exe $b --surface $surface --key 1024-0 --runs 100/8 6000/8 --checkpoint-interval 60
python -B -X utf8 "$eng/coast_probe.py" "$dir/pose-24336" "$dir/pair-24336/samples.jsonl" --exe $b --surface $surface --key 1024-3 --runs 100/8 6000/8 --checkpoint-interval 60
Remove-Item Env:XGC_GRID_LAYOUT
python -B -X utf8 "$eng/stability.py" "$dir/default" $a $b --count 100000
foreach ($n in 175000,200000) {
    python -B -X utf8 "$eng/stability.py" "$dir/eight-$n" $a $b --count $n --threads 8
}
```

两版按实际顺序打点，按阶段名对齐。含 `pre_acquire_ns` 的记录先完成主通道，经过该段间隔后取图，再做显示转换。表中 `finish` 包括这段间隔，复算显示阶段时要扣除。取图前后两段绘制分别差分线程读数。每个 100 帧进程只有 99 个进程内相邻呈现间隔。取相邻帧开始间隔，加上下帧至呈现返回的累计时长，减去本帧对应值。开始间隔向下截断至整微秒，结果为下界，误差小于 1 微秒。设备端另算相邻帧最后一个通道结束间隔，保留预热末帧作为起点。两个时钟不相减。

## 原生分辨率与动态分组

[实测与取舍](../../Docs/决策记录.md#单模型动态分组与原生分辨率) · [时间序列、回读摘要与误差分布](evidence/parallel-clusters/)

在独立构建目录保留两份 Release `grid_bench`。基线 `grid-np.exe` 取 `b61ce45`，仅应用本节对应提交中 `grid_bench.rs` 和 `grid_bench/patrol.rs` 的夹具改动。候选 `grid-nq.exe` 额外应用同一提交中 `xgc-render/src` 的改动。保持项目材质、Rust 版本、编译选项与显卡相同。记录实际程序 SHA-256。下列命令在仓库根运行，`$a`、`$b` 指向基线、候选，`$dir` 指向新目录。按[同机互斥](../../tools/README.md#同机验证互斥)独占 Measure，逐组检查进程退出码与超期结果。

```powershell
$eng = 'xgc/bench/engines'
$surface = 'xgc/crates/xgc-render/examples/coast'
$env:XGC_GRID_LAYOUT = 'interleaved'
foreach ($n in 32768,24336) {
    foreach ($size in '1280x720','1600x900','1920x1080') {
        $tag = "$n-$size"
        python -B -X utf8 "$eng/coast_trace.py" "$dir/device-$tag" --programs $a --device --count $n --surface $surface --extent $size
    }
}
Remove-Item Env:XGC_GRID_LAYOUT
python -B -X utf8 "$eng/stability.py" "$dir/control-100000" $a $b --count 100000
python -B -X utf8 "$eng/stability.py" "$dir/reverse-100000" $b $a --count 100000
foreach ($n in 175000,200000,250000) {
    python -B -X utf8 "$eng/stability.py" "$dir/control-$n" $a $b --count $n --threads 8
    python -B -X utf8 "$eng/stability.py" "$dir/reverse-$n" $b $a --count $n --threads 8
}
$env:XGC_GRID_LAYOUT = 'interleaved'
foreach ($n in 32768,24336) {
    foreach ($size in '1280x720','1600x900','1920x1080') {
        $tag = "$n-$size"
        python -B -X utf8 "$eng/window_shadows.py" "$dir/pair-$tag" $a $b --count $n --surface $surface --identical --surface-all --extent $size
        python -B -X utf8 "$eng/window_shadows.py" "$dir/long-$tag" $b --count $n --surface $surface --identical --long --extent $size
        $long = "$dir/long-$tag/samples.jsonl"
        python -B -X utf8 "$eng/coast_trace.py" $long --reference "$dir/pair-$tag/samples.jsonl"
        python -B -X utf8 "$eng/shadow_regions.py" $long "$dir/regions-$tag.jsonl" --frames "$dir/long-$tag/1-grid-nq"
    }
}
Remove-Item Env:XGC_GRID_LAYOUT
```

单模型两组各五轮按奇偶轮交换顺序，最后各长测末项程序一次。短测还包含切场对照。统计指定体数时只取相应的动态行，配对变化都按候选除以基线减一。另在 `xgc/bench/engines` 导入 `frame_phases as fp`，每份程序在 10 万、17.5 万和 20 万各调用 `fp.measure(folder, exe, fp.plan([f"{n}d"], 24, 6000), threads=1 if n == 100000 else 8)`。传入绝对路径的 `Path` 对象。去掉预热后按同帧对齐 `phase_ns` 与 `frame_us`。

海岸固定交错布局、相机和四级投影负载。只有 `grid_bench` 使用 `XGC_GRID_EXTENT`，缺省 1280×720，1080p 在本机采用无边框窗口。以实际客户区、完整 RGBA 字节数和每级工作记录核对。不同分辨率分别对照本档的 4096² 参考，各档内部的 16 张图需逐字节一致。GPU 时间戳只用于定位瓶颈。正式长短测均关闭分段采集。

## 刚体更新与分组融合

[原始记录](evidence/moving-blocks/) · [实测与权衡](../../Docs/决策记录.md#刚体更新与分组融合) · [运动与深度回放](engines/instance_replay.py)

在仓库根按[同机互斥](../../tools/README.md#同机验证互斥)分开构建和测量。两个版本分别构建 `cargo build --manifest-path xgc/Cargo.toml --locked --release -p xgc-player --example grid_bench`。用 `$a` 指向 `4815a49` 的 `grid-ns.exe`，`$b` 指向第一版直接分组的 `grid-nt.exe`，只用于复核单线程回退。复查上轮波动用的 `$prior` 是[上轮基线](#转向海岸与多模型相机剔除) `grid-nr.exe`。在本版用 `cargo test --manifest-path xgc/Cargo.toml --locked --release -p xgc-render --lib --test cluster_motion --no-run` 生成两个测试程序，分别记作 `$render` 和 `$motion`。全程采用独立新目录 `$dir`。

单模型实窗用 Measure。两组各五对，各自交替，组间换序。每组只给末项追加 6,000 帧。脚本在单线程档移除线程环境变量，验证默认行为。分段另起进程记录，在 Windows 上为每帧取七个调用线程时间点。按帧把 `mapping`、`rigid` 和 `clusters` 相加，避免块内建组的计时归属变化影响比较。

```powershell
$eng = 'xgc/bench/engines'
$surface = 'xgc/crates/xgc-render/examples/coast'
foreach ($n in 100000,175000,200000,250000) {
    $opts = @()
    if ($n -gt 100000) { $opts = @('--threads', '8') }
    python -B -X utf8 "$eng/stability.py" "$dir/control-$n" $a $b --count $n @opts
    python -B -X utf8 "$eng/stability.py" "$dir/reverse-$n" $b $a --count $n @opts
}
@"
import sys, os
from pathlib import Path
sys.path.insert(0, "xgc/bench/engines")
import frame_phases as fp
root, prior, a, b = map(Path, sys.argv[1:])
os.environ["XGC_GRID_THREAD"] = "1"
for n, workers, programs in [(200000, 8, [prior, a, b]), (100000, 1, [a, b])]:
    for exe in programs:
        fp.measure(root/f"phase-{n}-{exe.stem}", exe, fp.plan([f"{n}d"], 24, 6000), threads=workers)
"@ | python -B -X utf8 - $dir $prior $a $b
```

实窗设备诊断和第四级离屏回放均用 Measure。本节原测只比较同帧的绘制列表和光栅条件，八项轮换顺序，每项每轮 40 次，共五轮。当前脚本另测[球面索引和投影覆盖](#单线程分组与远级阴影)，仍以原始全量深度为对照。每次取自身时间戳差。时间戳每轮单独归零，各试验的绘制列表有交集，禁止累加子项推算完整一帧。

```powershell
$env:XGC_GRID_LAYOUT = 'interleaved'
python -B -X utf8 "$eng/coast_trace.py" "$dir/device" --programs $a --thread --device --count 32768 --surface $surface --extent 1920x1080
python -B -X utf8 "$eng/instance_replay.py" "$dir/far" $render --grid $a --surface $surface
Remove-Item Env:XGC_GRID_LAYOUT
```

用 Window 运行 `python -B -X utf8 "$eng/instance_replay.py" "$dir/temporal" $motion`，保存 320 帧的全量、默认和八线程 RGBA 与可见性。读回任务只验画面。仓库保留摘要、工作量和原始计时，原图及回放输入在本机。用 Cpu 运行 `python -B -X utf8 xgc/bench/engines/test_grid.py -k test_moving_blocks` 复核。

### 如何复核分组实验

所有版本共用 `4815a49` 的实窗程序 `grid-ns.exe` 作基线。根据下表的提交分别编译，替换上节的 `$b` 和 `$motion`，每版都用新目录。四档表示 10 万、17.5 万、20 万和 25 万的正反向两组。两档表示只测默认 10 万和八线程 20 万的首组五对及候选 6,000 帧。六版均取这两档的独立分段和 320 帧运动。第一版另留基线分段与第四级阴影回放。

| 版本 | 单模型 | 程序和记录 | 复核内容 |
|---|---|---|---|
| `d99f504` | 四档 | [grid-nt](evidence/moving-blocks/) | 逐行直接建组 |
| `731bb17` | 两档 | [grid-nu](evidence/batch-bounds/) | 每 128 行暂存合并 |
| `ebc3015` | 两档 | [grid-nv](evidence/block-scratch/) | 每块保留世界盒 |
| `0ce2358` | 两档 | [grid-nw](evidence/moving-schedule/) | 单线程顺序追加，八线程直接分组 |
| `36cedd0` | 两档 | [grid-nx](evidence/moving-ranges/) | 单线程定长切片写入 |
| 本节提交 | 四档 | [grid-ny](evidence/rigid-stream/) | 内联行变换，复跑两档海岸 |

### 刚体行更新的最终对照

[最终候选原始记录](evidence/rigid-stream/)按本节方法，将 `$b` 改成本版 `grid-ny.exe`，仍用 `4815a49` 作 `$a`。重跑四档正反向、两档分段和 320 帧运动。分段脚本的程序列表只保留 `[b]`。额外测多模型交错海岸横移和转向。以下在仓库根用独立新目录、按 Measure 独占运行。

```powershell
foreach ($layout in 'interleaved','turn') {
    $env:XGC_GRID_LAYOUT = $layout
    foreach ($n in 32768,24336) {
        $pair = "$dir/$layout-$n"
        python -B -X utf8 "$eng/window_shadows.py" $pair $a $b --identical --surface-all --count $n --surface $surface --extent 1920x1080
        python -B -X utf8 "$eng/window_shadows.py" "$pair/long" $b --long --identical --count $n --surface $surface --extent 1920x1080
        python -B -X utf8 "$eng/coast_trace.py" "$pair/long/samples.jsonl" --reference "$pair/samples.jsonl"
    }
}
Remove-Item Env:XGC_GRID_LAYOUT
```

在 Cpu 锁下复核 `python -B -X utf8 xgc/bench/engines/test_grid.py -k test_moving_blocks`。运动序列六版只允许活动线程数不同。海岸要求短测与长测在重合相位的投影与颜色一致，转向时额外逐步核对主相机剔除数。

## 单线程分组与远级阴影

[结果和适用范围](../../Docs/决策记录.md#单线程分组与远级阴影) · [实窗、离屏与分段原始记录](evidence/cluster-union/) · [投影回放](engines/instance_replay.py)

沿用[刚体实窗的构建、隔离与计时方法](#刚体更新与分组融合)。从仓库根执行。`$old` 指向 `4815a49` 的 `grid-ns.exe`，`$a` 指向 `392d6ac` 的 `grid-ny.exe`，`$b` 指向本节提交的 `grid-nz.exe`。Rust 库测试和运动测试分别用本节的 `$render` 与 `$motion`。工作目录和变量均为本树专用。前三条只比较默认单线程。每次五轮，每轮反转程序顺序，末项再跑 6,000 帧。前测单列，不并入三版配对。

```powershell
$eng = 'xgc/bench/engines'
$surface = 'xgc/crates/xgc-render/examples/coast'
python -B -X utf8 "$eng/stability.py" "$dir/before-100000" $old $a --count 100000
python -B -X utf8 "$eng/stability.py" "$dir/control-100000" $old $a $b --count 100000
python -B -X utf8 "$eng/stability.py" "$dir/reverse-100000" $b $a $old --count 100000
foreach ($n in 175000,200000,250000) {
    python -B -X utf8 "$eng/stability.py" "$dir/control-$n" $a $b --count $n --threads 8
}
foreach ($n in 250000,200000,175000) {
    python -B -X utf8 "$eng/stability.py" "$dir/reverse-$n" $b $a --count $n --threads 8
}
python -B -X utf8 "$eng/instance_replay.py" "$dir/proxy" $render --grid $b --surface $surface
```

上面各项用 Measure。20 万体另做一次独立复验。先用 `$b $a` 跑 `repeat-reverse-200000`，再用 `$a $b` 跑 `repeat-control-200000`，两次均传 `--count 200000 --threads 8`。按先后两次分别统计，不挑较快一组。分段按上节脚本将循环改为 `[(100000, 1, [a, b]), (200000, 8, [a, b])]`。1080p 横移和转向沿用上节两档海岸命令。320 帧运动单独用 Window，调用 `python -B -X utf8 "$eng/instance_replay.py" "$dir/temporal" $motion`。结果只能用于工作量和画面校验。

前测 `fourth.jsonl` 使用 `392d6ac` 的脚本、实窗和库测试复核八项。新测 `proxy.jsonl` 在相同海岸相位增加八种球面索引，回放始终使用原捕获的方向光投影与投射体矩阵。每轮 16 项依次轮转 48 次，共五轮。球体单独回读只核对轮廓。按清除值 1 区分覆盖，分别计减少、新增以及两侧均有几何且深度不同的纹素。深度误差只在最后一类上取绝对差的 P99 和最大值。以第四级光照矩阵和物体矩阵的乘积求解析球体横纵投影直径，记录两者较大者的最小值、中位数与最大值。

按 Cpu 锁运行 `python -B -X utf8 xgc/bench/engines/test_grid.py` 校验顺序、程序摘要、分段、全图与覆盖计数，按原始微秒值复算整帧统计。

## 球面索引与跨级投影

[测量结论](../../Docs/决策记录.md#球面索引与跨级投影) · [实窗、深度与颜色记录](evidence/sphere-poles/) · [受光面场景](../crates/xgc-render/src/shadow/tests/receiver.rs) · [逐帧分析](engines/receiver.py)

沿用[刚体实窗的隔离和构建](#刚体更新与分组融合)。从仓库根执行，`$a` 指向 `57c82af` 的 `grid-nz.exe`，`$b` 指向本节的 `grid-oa.exe`。用 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --lib --release --no-run` 构建本节的库测试程序 `$render`。每次采集用新的空父目录 `$dir`，各子目录应尚不存在。独立进程按顺序执行，每个进程都检查退出码。

**图像用 Window 锁。** `receiver.py` 采集时使用 NumPy，归档复核只用标准库。在首轮 `probe.jsonl` 中，原生成器输出完整网格，实验构造北极候选。复测 `receiver.jsonl` 由生产生成器提供北极方案，实验还原完整网格。`oblique.jsonl` 调整光向与球体横坐标，确保全程都能观察阴影。三次使用同一顺序的五路输入。下列命令重建后两次采集并核验原始对照。

```powershell
$eng = 'xgc/bench/engines'
$surface = 'xgc/crates/xgc-render/examples/coast'
python -B -X utf8 "$eng/receiver.py" "$dir/receiver" --test $render
python -B -X utf8 "$eng/receiver.py" "$dir/oblique" --test $render --oblique
python -B -X utf8 "$eng/receiver.py" xgc/bench/evidence/sphere-poles/probe.jsonl
python -B -X utf8 "$eng/receiver.py" xgc/bench/evidence/sphere-poles/receiver.jsonl
$env:XGC_GRID_LAYOUT = 'turn'
foreach ($n in 32768,24336) {
    python -B -X utf8 "$eng/coast_turn.py" "$dir/images-$n" $b --count $n --surface $surface
}
Remove-Item Env:XGC_GRID_LAYOUT
```

湿墙按帧记录距离、光向、切分和级联。复测还从上传的帧参数读取四组光源矩阵，按每个球心的裁剪深度加减半径乘深度行向量长度，再求四个球的并集。`caster_z` 给出逐级区间，上界小于零说明四球全在该级光源近面之外。每个 `changes` 子数组前四项为相对完整网格逐级深度变化的纹素数，第五项是 HDR 颜色变化的像素数。`rgba` 包含完整网格和四个对照的显示缓冲摘要。`rgb` 四列依次为像素差异数、RGB 绝对差总和、最大通道差和相邻帧有符号残差之差的绝对值总和，首帧最后一列为零。结果按当前帧是否进入融合区分别统计。海岸两档转向独立读回每帧，对齐[相机筛选](evidence/turn-camera/)的同一 240 帧轨迹。读回和计时分开。

**帧时用 Measure 锁。** 先单独记录设备时间戳及调用线程，两种起跑顺序各五对。第四级回放沿用[前次的 16 项轮转](#单线程分组与远级阴影)。正式帧时使用无分段程序，横移与转向各做五对再单跑末版。单模型另跑四档。

```powershell
$env:XGC_GRID_LAYOUT = 'interleaved'
python -B -X utf8 "$eng/coast_trace.py" "$dir/device" --programs $a $b --count 32768 --surface $surface --device --thread --extent 1920x1080
python -B -X utf8 "$eng/coast_trace.py" "$dir/reverse" --programs $b $a --count 32768 --surface $surface --device --thread --extent 1920x1080
python -B -X utf8 "$eng/instance_replay.py" "$dir/proxy" $render --grid $b --surface $surface
foreach ($layout in 'interleaved','turn') {
    $env:XGC_GRID_LAYOUT = $layout
    foreach ($n in 32768,24336) {
        python -B -X utf8 "$eng/window_shadows.py" "$dir/$layout-$n" $a $b --identical --count $n --surface $surface --surface-all --extent 1920x1080
        python -B -X utf8 "$eng/window_shadows.py" "$dir/$layout-long-$n" $b --identical --long --count $n --surface $surface --extent 1920x1080
    }
}
Remove-Item Env:XGC_GRID_LAYOUT
python -B -X utf8 "$eng/stability.py" "$dir/control-100000" $a $b --count 100000
foreach ($n in 175000,200000,250000) {
    python -B -X utf8 "$eng/stability.py" "$dir/control-$n" $a $b --count $n --threads 8
}
```

单模型十万体再用 `python -B -X utf8 "$eng/stability.py" "$dir/other-100000" $b $a --count 100000` 交换首发程序，保持默认线程数并补原版长测。另对 32,768 体横移长测做双向对照。设置 `XGC_GRID_LAYOUT=interleaved`，按 `$a $b $b $a` 顺序单独运行上面的 `window_shadows.py` 长测命令，依次使用 `repeat-1` 到 `repeat-4` 四个新目录。对齐前 100 帧、重放的 16 张图像和整段投射记录。首次长测留在主表，另列四次复测，不替换首测。

用 Cpu 锁执行 `python -B -X utf8 xgc/bench/engines/test_grid.py`。核验程序与材质摘要、实际工作线程、相机和投射数量、逐帧图像及计时统计。

## 画外投射体与级联深度

[测量结论](../../Docs/决策记录.md#画外投射体与级联深度) · [原始记录](evidence/caster-depth/) · [受光轨迹](engines/receiver.py) · [逐帧差分](engines/depth_images.py)

以 `4ab180d` 作对照。先保留它的 Release `grid_bench` 和渲染库测试程序，再重建本版。以下从仓库根执行，`$a` 和 `$b` 分别指向两版改名的 `grid-oa.exe` 和 `grid-ob.exe`，`$render` 为本版的 Release 渲染库测试程序，`$dir` 用空目录。按[同机互斥](../../tools/README.md#同机验证互斥)分开执行各组。运行程序前固定当前工作树和临时数据目录，清空探针环境变量。

**Window 组核对像素。** 复测旧版可用基线检出的[原采集步骤](#球面索引与跨级投影)，保留两份湿墙与两档转向的 RGBA。修正前另执行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --lib offscreen_spheres_have_valid_depth_across_splits`，需要先把本轮该用例单独放到旧拟合上。新拟合必须通过相同测试和 `upstream_depth_preserves_xy_and_bias_and_caps_distant_outliers`。

```powershell
$eng = 'xgc/bench/engines'
$surface = 'xgc/crates/xgc-render/examples/coast'
python -B -X utf8 "$eng/receiver.py" "$dir/vertical" --test $render
python -B -X utf8 "$eng/receiver.py" "$dir/zenith" --test $render --reference
python -B -X utf8 "$eng/receiver.py" "$dir/oblique" --test $render --oblique
python -B -X utf8 "$eng/receiver.py" "$dir/diagonal" --test $render --oblique --reference
$env:XGC_GRID_LAYOUT = 'turn'
foreach ($n in 32768,24336) {
    python -B -X utf8 "$eng/coast_turn.py" "$dir/images-$n" $b --count $n --surface $surface
}
Remove-Item Env:XGC_GRID_LAYOUT
```

**Cpu 组复算。** `--reference` 把墙后、横向投影不覆盖球影的远处盒子升到 1,500 米，使每级都吃满额外 120 米。核对相机切分、光向、投射球的深度并集、实际深度写入以及移除四球后的 HDR 和显示差。混合带两级都要有深度变化。以 `spans × depth_scale` 复核两个范围对应相同的受光跨度。宽范围只用于隔离深度量化与偏置的影响。

```powershell
foreach ($pair in 'vertical-zenith','oblique-diagonal') {
    $lit,$wide = $pair.Split('-')
    python -B -X utf8 "$eng/receiver.py" "$dir/$lit/samples.jsonl" --compare "$dir/$wide/samples.jsonl"
    foreach ($view in 'north','empty') {
        python -B -X utf8 "$eng/depth_images.py" "$dir/$wide" "$dir/$lit" "$dir/$pair-$view.jsonl" $view
    }
}
```

用相同的差分命令把第一目录换成旧版 `receiver` 或 `oblique`，对应归档名中的 `start` 或 `slant`。海岸则传入旧版和新版转向读回目录，最后一项用 `turn`。首次复算需 NumPy，逐帧检查文件大小、两端 SHA-256 和透明度，记录变化像素数、RGB 绝对差总和、最大通道差及相邻帧有符号残差变化的绝对和。仓库只保存摘要和数值，`test_grid.py` 从两端记录重查来源、顺序和数值约束。重算像素需要本机原始 RGBA 或重新采集。

**Measure 组实窗。** 开启阴影后画面可能有意变化。`--lighting-pair` 同一轮起跑顺序交替，双方各自保留 16 张固定相位图和误差，五轮要求同版完全相同。对照 `order.jsonl` 检查轮次、设备及材质。另核对关闭阴影四相位同图、旧版与前次记录同图、本版长短测同图。设备时间戳与正式帧时分开。

```powershell
$env:XGC_GRID_LAYOUT = 'interleaved'
python -B -X utf8 "$eng/coast_trace.py" "$dir/device" --programs $a $b --count 32768 --surface $surface --device --thread --extent 1920x1080 --lighting-pair
python -B -X utf8 "$eng/coast_trace.py" "$dir/reverse" --programs $b $a --count 32768 --surface $surface --device --thread --extent 1920x1080 --lighting-pair
foreach ($layout in 'interleaved','turn') {
    $env:XGC_GRID_LAYOUT = $layout
    foreach ($n in 32768,24336) {
        $case = "$dir/$layout-$n"
        python -B -X utf8 "$eng/window_shadows.py" $case $a $b --lighting-pair --count $n --surface $surface --extent 1920x1080
        python -B -X utf8 "$eng/window_shadows.py" "$case/long" $b --identical --long --count $n --surface $surface --extent 1920x1080
        python -B -X utf8 "$eng/coast_trace.py" "$case/long/samples.jsonl" --reference "$case/grid-ob/samples.jsonl"
    }
}
Remove-Item Env:XGC_GRID_LAYOUT
python -B -X utf8 "$eng/stability.py" "$dir/model-100000" $a $b --count 100000
foreach ($n in 175000,200000,250000) {
    python -B -X utf8 "$eng/stability.py" "$dir/model-$n" $a $b --count $n --threads 8
}
python -B -X utf8 "$eng/stability.py" "$dir/other-100000" $b $a --count 100000
python -B -X utf8 "$eng/stability.py" "$dir/other-175000" $b $a --count 175000 --threads 8
python -B -X utf8 "$eng/stability.py" "$dir/again-oa-100000" $a --count 100000
python -B -X utf8 "$eng/stability.py" "$dir/again-ob-100000" $b --count 100000
```

单线程最后两个单程序批次用于反向复核长测。各自五轮短测没有交替，单独留档，不计入短测配对。

完成计时后用 Cpu 锁执行 `python -B -X utf8 "$eng/depth_images.py" "$case/grid-oa" "$case/grid-ob" "$case/fixed.jsonl" fixed`。对每个场景各读两版首轮固定相位，复核 16 张原图的摘要，再让 512²、1024² 分别与另一版的 4096² 图比较。这样可以固定同一版参考观察改动，也能查出参考本身变化对指标的影响。

归档按 `场景-体数-程序` 保存各自的 `samples.jsonl`，`long` 为单独 6,000 帧，`device` 和 `reverse` 使用带设备、线程分段的 `profile.jsonl`。单模型的末轮只跑最后一份程序。帧时比较使用同序号短轮的比值中位数，设备按每百帧中位数配对。

## 转向遮挡与千帧慢帧

[结果和限制](../../Docs/决策记录.md#转向遮挡与千帧慢帧) · [逐帧证据](evidence/cascade-journey/) · [三角形对照](../crates/xgc-player/examples/grid_bench/visibility.rs) · [采集与校验](engines/coast_turn.py)

从仓库根运行。按照[同机互斥](../../tools/README.md#同机验证互斥)分开构建、计时、读回与复算。三份程序都执行 `cargo build --manifest-path xgc/Cargo.toml --locked --release -p xgc-player --example grid_bench`。按提交分别保留 `4ab180d`、`74d2ca0` 和本轮程序为 `grid-oa.exe`、`grid-ob.exe`、`grid-oc.exe`，用 `$a`、`$b`、`$c` 指向它们，用 `$dir` 指向新的临时目录。各组从没有 `XGC_GRID_*` 环境变量的进程启动。每条命令成功再继续。

**Measure 组**使用原两份程序，先正序后反序。每组五轮，奇数轮按参数顺序，偶数轮交换。每轮四档各预热 24 帧、计 1,000 帧，最后的程序再独立跑 6,000 帧。对同序号轮次计算新版除以旧版减一，再取十对的中位数。各段 P99 取排序后第 `ceil(0.99 × 帧数)` 项，从 1 起算。

```powershell
$eng = 'xgc/bench/engines'
python -B -X utf8 "$eng/stability.py" "$dir/first" $a $b --threads 8 --count 175000 --frames 1000
python -B -X utf8 "$eng/stability.py" "$dir/second" $b $a --threads 8 --count 175000 --frames 1000
```

另在 Measure 下独立执行以下十个诊断进程。只跑第一档。保留每次的 `samples.jsonl` 和实际启动顺序。每轮按整帧耗时选最慢十帧，每段减去同轮千帧的本段中位数，找出该帧增加最多的阶段。另取前 100 帧直接用这 100 帧的分段中位数做对照并选最慢两帧，包含 P99 所在的帧。

```powershell
@'
import os, sys
from pathlib import Path
sys.path.insert(0, "xgc/bench/engines")
import frame_phases as fp
folder, a, b = map(Path, sys.argv[1:])
os.environ["XGC_GRID_THREAD"] = "1"
for i in range(1, 6):
    for exe in ([a, b] if i % 2 else [b, a]):
        fp.measure(folder/f"trace-{i}-{exe.stem}", exe, fp.plan(["175000d"], 24, 1000), threads=8)
'@ | python -B -X utf8 - $dir $a $b
```

**Window 组**只做图像核对。两个版本均读回 240 帧，旧版可复用已核对的转向原图。保存每档旧版的 `frames.json` 和 `turn-0.rgba` 到 `turn-239.rgba`。分别为两档预留足够的临时空间，四套原图共约 7.42 GiB。对照的项目材质、画幅、帧数和旧图摘要必须匹配。禁止把含读回或光线查询的进程计入帧时。

```powershell
$surface = 'xgc/crates/xgc-render/examples/coast'
$env:XGC_GRID_LAYOUT = 'turn'
foreach ($n in 32768,24336) {
    python -B -X utf8 "$eng/coast_turn.py" "$dir/old-$n" $a --count $n --surface $surface
    python -B -X utf8 "$eng/coast_turn.py" "$dir/rays-$n" $c --count $n --surface $surface --reference "$dir/old-$n"
}
Remove-Item Env:XGC_GRID_LAYOUT
```

**Cpu 组**核对独立差分。先按同档 `caster-depth/frames-体数.jsonl` 复核新图、投影和相机计数，旧图对照 `sphere-poles` 的同名记录。另可按以下步骤重算差分并校验每帧。归档的 `poses` 和 `rays` 分别取自 `frames.json` 和 `visibility.jsonl`，本地原图不提交。

```powershell
foreach ($n in 32768,24336) {
    python -B -X utf8 "$eng/depth_images.py" "$dir/old-$n" "$dir/rays-$n" "$dir/diff-$n.jsonl" turn
    python -B -X utf8 -c "import sys,pathlib;sys.path.insert(0,'xgc/bench/engines');import coast_turn;print(coast_turn.verify_visibility(*map(pathlib.Path,sys.argv[1:])))" "$dir/rays-$n/visibility.jsonl" "$dir/diff-$n.jsonl"
}
python -B -X utf8 "$eng/test_grid.py" GridTests.test_cascade_journey_visibility GridTests.test_cascade_journey_thousand_frames GridTests.test_turn_frames_are_excluded_from_timing
```

`counts` 计像素，`energy` 累计三个通道的绝对码值差。行按墙面有挡、墙面无遮挡、刚体有挡、刚体无遮挡、背光面、未命中排列。列为变暗、变亮、同时有增有减。`largest` 是最大通道差第一次出现处的横坐标、纵坐标、行号和列号，均从零起算，完全相同的帧记为空。

## 无父链修订号与墙面覆盖

[测量结论](../../Docs/决策记录.md#无父链修订号与墙面覆盖) · [逐步和逐帧记录](evidence/root-slots/) · [层级负载](../crates/xgc-sim/tests/hierarchy_grid.rs) · [独立进程采集](engines/root_slots.py) · [墙面采样](../crates/xgc-player/examples/grid_bench/visibility.rs)

从仓库根执行。按[同机互斥](../../tools/README.md#同机验证互斥)分开读取数据、构建和计时。确保没有继承上轮的 `XGC_GRID_*` 变量。用 `$dir` 表示临时空目录，`$eng` 为 `xgc/bench/engines`。每条命令成功再继续。基线从 `9bac053` 构建，仅把本轮 `hierarchy_grid.rs` 测量夹具带入其独立工作树。两边均运行以下 Cpu 构建。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked --release -p xgc-sim --test hierarchy_grid --no-run
cargo build --manifest-path xgc/Cargo.toml --locked --release -p xgc-player --example grid_bench
```

**层级。** 两次构建的测试可执行程序另存为 `root-oc.exe` 与 `root-of.exe`。首次独立测量基线三次，再各做一次正序、反序的五对交替。两组中每轮只运行一次各自的 Release 进程。首帧用首次调用的墙钟耗时，含拓扑重建。稳态预热 24 步，采 100 步，只有 `HierarchySystem::run` 计入耗时。逐步检查稳态零分配、相机、网格位置与修订总量，最后逐实体检查修订号、跳过的槽位和状态哈希。七档顺序见 [CASES](engines/root_slots.py)，并覆盖含空隙及反序复用的槽位。五对中途实验见 `paired.jsonl` 和 `packed.jsonl`，只归档原始数据和诊断结论。

```powershell
$old = "$dir/root-oc.exe"
$new = "$dir/root-of.exe"
python -B -X utf8 "$eng/root_slots.py" "$dir/before.jsonl" $old
python -B -X utf8 "$eng/root_slots.py" "$dir/ranges.jsonl" $old $new
python -B -X utf8 "$eng/root_slots.py" "$dir/reverse.jsonl" $old $new --reverse
```

**实窗。** 两次构建的 `grid_bench` 分别另存为 `grid-oc.exe` 和 `grid-od.exe`。与层级计时一样使用 Measure 独占。两份程序都关闭附加几何检查和分段标记。单模型除了预热 24 帧，17.5 万体每轮采 1,000 帧，其他档每轮采 100 帧。每组最后一份程序另跑 6,000 帧。海岸交错横移和转向均启用项目材质，短测比较每档两版全部固定相位图和投射量，长测核对短测重叠部分。

```powershell
$a = "$dir/grid-oc.exe"
$b = "$dir/grid-od.exe"
foreach ($test in 'grid','back') {
    $pair = if ($test -eq 'grid') { $a, $b } else { $b, $a }
    python -B -X utf8 "$eng/stability.py" "$dir/$test-100000" @pair --count 100000
    python -B -X utf8 "$eng/stability.py" "$dir/$test-175000" @pair --count 175000 --frames 1000 --threads 8
}
foreach ($n in 200000,250000) {
    python -B -X utf8 "$eng/stability.py" "$dir/grid-$n" $a $b --count $n --threads 8
}
python -B -X utf8 "$eng/stability.py" "$dir/back-200000" $b $a --count 200000 --threads 8
python -B -X utf8 "$eng/stability.py" "$dir/single-grid-oc" $a --count 100000
python -B -X utf8 "$eng/stability.py" "$dir/single-grid-od" $b --count 100000
$surface = 'xgc/crates/xgc-render/examples/coast'
foreach ($n in 24336,32768) {
    foreach ($layout in 'interleaved','turn') {
        $env:XGC_GRID_LAYOUT = $layout
        $path = "$dir/$layout-$n"
        python -B -X utf8 "$eng/window_shadows.py" $path $a $b --count $n --identical --surface-all --surface $surface --extent 1920x1080
        python -B -X utf8 "$eng/window_shadows.py" "$path-long" $b --count $n --identical --long --surface $surface --extent 1920x1080
    }
}
foreach ($layout in 'interleaved','turn') {
    $env:XGC_GRID_LAYOUT = $layout
    $path = "$dir/back-$layout-32768"
    python -B -X utf8 "$eng/window_shadows.py" $path $b $a --count 32768 --identical --surface-all --surface $surface --extent 1920x1080
    python -B -X utf8 "$eng/window_shadows.py" "$path-long" $a --count 32768 --identical --long --surface $surface --extent 1920x1080
}
$env:XGC_GRID_LAYOUT = 'interleaved'
foreach ($file in $a,$b) {
    $name = [IO.Path]::GetFileNameWithoutExtension($file)
    python -B -X utf8 "$eng/coast_trace.py" "$dir/stages-$name" $file --count 32768 --surface $surface --extent 1920x1080 --shadows --thread --long
}
Remove-Item Env:XGC_GRID_LAYOUT
```

先跑 24,336 体，再跑 32,768 体，每档先横移、后转向。32,768 体追加交换首发顺序的两组和原版长测。两版长测逐帧比较阴影工作量，转向再比较相机剔除。短测对应长测前 124 帧和末尾 16 个固定姿态。最后对横移压力档另采原版和候选的调用线程与阴影分段，保留各自的 `profile.jsonl`，分段结果单列。

十万体两个独立单程序批次用来反转长测顺序，短轮单列，不混入十对。另在独立的 Measure 组按[千帧分段命令](#转向遮挡与千帧慢帧)替换为本轮的 `$a`、`$b`，只测 17.5 万体。每版五次，每次 1,000 帧。帧时与正式窗口分开，保留 `trace-order.jsonl`、墙钟、调用线程周期和上传字节数。

**墙面。** 按[转向遮挡与千帧慢帧](#转向遮挡与千帧慢帧)的 Window 步骤，保留最初 `4ab180d` 的两档旧图作为 `--reference`，改用这次的 `grid-od.exe` 读回并执行 `depth_images.py`。同一分辨率和轨迹下，逐帧画面及中心点分类必须与 `9bac053` 一致。只对中心在接影墙且 RGB 有差异的像素增采 16 点。两个轴取像素内的 1/8、3/8、5/8、7/8。中心有挡、未挡两行和原有三种方向分别统计，`wall_counts` 和 `wall_energy` 的最后一维有 18 档。0 至 16 表示全部样点均在向光墙面时的遮挡数。只要有样点落到其他表面、背面或背景，就归入第 17 档。独立读回不供计时。

```powershell
foreach ($n in 24336,32768) {
    python -B -X utf8 -c "import sys,pathlib;sys.path.insert(0,'xgc/bench/engines');import coast_turn;print(coast_turn.wall_coverage(*map(pathlib.Path,sys.argv[1:])))" "$dir/rays-$n/visibility.jsonl" "xgc/bench/evidence/cascade-journey/rays-$n.jsonl"
}
python -B -X utf8 "$eng/test_grid.py" GridTests.test_root_slot_timings_and_versions GridTests.test_root_slot_windows GridTests.test_root_slot_coast_stages GridTests.test_wall_coverage_matches_changed_pixels
```

## 海岸长测的设备时间戳

[结论与限制](../../Docs/决策记录.md#海岸长测的设备时间戳) · [逐帧数据](evidence/coast-device-long/) · [时间线复算](engines/coast_trace.py) · [通道与提交采集](../crates/xgc-render/src/gpu/timestamps.rs)

从仓库根执行，使用 [Cpu 锁](../../tools/README.md#同机验证互斥)构建。将 `grid_bench` 的 Release 程序单独存为 `$dir/grid-of.exe`。两条路线按横移、转向顺序取得 Measure 独占，关闭无关的 `XGC_GRID_*` 设置。使用已有的原生海岸材质，不变更阴影范围、分辨率和实体数。

```powershell
cargo build --manifest-path xgc/Cargo.toml --locked --release -p xgc-player --example grid_bench
```

```powershell
$eng = 'xgc/bench/engines'
$surface = 'xgc/crates/xgc-render/examples/coast'
$exe = "$dir/grid-of.exe"
foreach ($layout in 'interleaved','turn') {
    $env:XGC_GRID_LAYOUT = $layout
    $short = "$dir/$layout-32768"
    $long = "$short-device"
    python -B -X utf8 "$eng/window_shadows.py" $short $exe --count 32768 --identical --surface $surface --extent 1920x1080
    python -B -X utf8 "$eng/coast_trace.py" $long --programs $exe --count 32768 --surface $surface --extent 1920x1080 --device --thread --long
    python -B -X utf8 "$eng/coast_trace.py" "$long/profile.jsonl" --reference "$short/samples.jsonl"
    python -B -X utf8 "$eng/coast_trace.py" "$long/profile.jsonl" --timeline
}
Remove-Item Env:XGC_GRID_LAYOUT
```

每条路线先测五轮各 100 帧，关闭分段。另开一个进程预热 24 帧，再连续计 6,000 帧，同时记录调用线程、队列提交和 GPU。固定姿态的 16 张回读在计时外。每帧六个通道，各有起止时间戳，另有三次提交。核对 6,024 个累计边界及通道顺序。证据目录以场景名保存短测 `samples.jsonl`，长测 `profile.jsonl` 再加 `-device`。用 Cpu 锁执行以下回归。

```powershell
python -B -X utf8 "$eng/test_grid.py" GridTests.test_long_coast_device_capture_keeps_one_continuous_process GridTests.test_device_timeline_keeps_boundaries_and_both_clocks GridTests.test_continuous_gpu_work_matches_uninstrumented_coast GridTests.test_camera_cycles_compare_the_same_phases
```

`--timeline` 只接收一轮连续长测。整帧来自调用线程相邻帧起点差，单位为微秒。设备间隔取六通道中最晚的结束时间与上一帧对应值之差，单位为纳秒，首帧用最后一个预热帧作对照。两项独立按精确的 1/60 秒判断。`cpu`、`gpu` 分别给出每千帧超期数及全程最长连续超期帧数。`overlap` 逐项为设备帧号减去整帧帧号、存在配对的整帧超期数、其中设备间隔也超期的次数。只比较同一进程，首尾缺失的邻帧不计入分母。不得直接相减两个时钟的时间戳或用设备结束间隔推算显示延迟。

`delta_correlation` 的两行分别来自前后各 3,000 帧。各列与 `overlap` 的偏移一致，按 −8 至 +8 帧排列。每半段留出首尾各八帧，对整帧耗时与设备结束间隔各自做相邻一阶差分，再对齐 2,983 对差值计算皮尔逊相关系数。任一侧差值恒定时输出 `null`。此项只用于定位错开的尖峰与周期，不解释为延迟或固定排队深度。

输出中的 `camera_cycles` 将整帧按 240 步分组，列出每组超期次数。它把最初和最后 960 帧按相机位置配对，给出两端耗时中位数、逐对差值中位数（微秒）及变慢次数。物体的自转和位移独立于相机周期。同样可对没有设备时间戳的正式长测复算。

```powershell
foreach ($prefix in '','back-') {
    $log = "xgc/bench/evidence/root-slots/${prefix}interleaved-32768-long.jsonl"
    python -B -X utf8 -c "import sys,json,pathlib;sys.path.insert(0,sys.argv[1]);import coast_trace;print(coast_trace.camera_cycles(json.loads(pathlib.Path(sys.argv[2]).read_text().splitlines()[-1])['frame_us']))" $eng $log
}
```

**改变呈现请求的独立试验。** `grid-of` 从 `b4df8ee` 只改 [grid_bench.rs](../crates/xgc-player/examples/grid_bench.rs) 里 `if device_trace` 的通道和提交计数，尚未增加墙面取样。`grid-og` 在同一文件的 `config.present_mode = wgpu::PresentMode::Immediate;` 后临时增加 `config.desired_maximum_frame_latency = 1;`。两版分别构建，试验后恢复原值。归档的程序摘要可在各文件首行核对。重新测量请用独立输出目录，记录重建程序自己的摘要。

```powershell
$trial = "$dir/grid-og.exe"
foreach ($layout in 'interleaved','turn') {
    $env:XGC_GRID_LAYOUT = $layout
    $pair = "$dir/one-$layout-32768"
    python -B -X utf8 "$eng/window_shadows.py" $pair $exe $trial --count 32768 --identical --surface-all --surface $surface --extent 1920x1080
    python -B -X utf8 "$eng/coast_trace.py" "$pair-device" --programs $trial --count 32768 --surface $surface --extent 1920x1080 --device --thread --long
    python -B -X utf8 "$eng/coast_trace.py" "$pair-device/profile.jsonl" --reference "$pair/samples.jsonl"
    python -B -X utf8 "$eng/coast_trace.py" "$pair-device/profile.jsonl" --timeline
}
Remove-Item Env:XGC_GRID_LAYOUT
```

**墙面复核。** 保存本轮完成后的 Release 程序为 `grid-oi.exe`。按[前轮墙面步骤](#无父链修订号与墙面覆盖)准备 `4ab180d` 的相同场景 240 帧原图和 `frames.json`。在 Window 锁内运行第一段。实窗先取颜色，几何检测发现墙面疑点时在同一世界状态重绘并核对完整 RGBA，再存四层阴影深度和帧参数。此过程只验证画面，不与计时同跑。原图、帧参数及深度全图合计约 10 GB，保留在本机。

```powershell
$env:XGC_GRID_LAYOUT = 'turn'
foreach ($n in 24336,32768) {
    python -B -X utf8 "$eng/coast_turn.py" "$dir/wall-$n" "$dir/grid-oi.exe" --count $n --surface $surface --reference "$dir/oa-images-$n" --wall-depth
}
Remove-Item Env:XGC_GRID_LAYOUT
```

在 Cpu 锁内执行下段。第一条从完整回读生成新文件。已有归档时可以跳过生成，直接对归档执行第二条。

```powershell
foreach ($n in 24336,32768) {
    python -B -X utf8 "$eng/wall_filter.py" "$dir/wall-$n.jsonl" --count $n --extract "$dir/wall-$n" "$dir/oa-images-$n"
    python -B -X utf8 "$eng/wall_filter.py" "xgc/bench/evidence/coast-device-long/wall-$n.jsonl" --count $n
}
python -B -X utf8 "$eng/test_grid.py" GridTests.test_shadow_texel_weights_and_cascade_band GridTests.test_wall_filter_evidence
```

[复算脚本](engines/wall_filter.py)按帧核对旧图和新图摘要、独立几何分类、相机、投射和剔除工作量。每个疑点保留世界交点、各级四邻深度、前后帧及当前帧投影位置和两版 RGB。按[实际着色程序](../crates/xgc-render/src/scene_shading.wgsl)的分级、偏置、比较插值、轮廓校正和级间混合复算。最近纹素按四点中权重最大者选，等距时给出上下界。`neighbors_only` 表示最近纹素在偏置范围内始终受光，但四点过滤的遮挡系数下界大于 1%。`isolated` 只统计前后帧均能投回屏幕、且两版在这两个投影位置颜色均相同的中心变化。

## 海岸阴影档位与显卡负载

[决策和原始结果](../../Docs/决策记录.md#海岸阴影档位与显卡负载) · [归档](evidence/coast-texels/) · [传感器](engines/coast_power.py) · [纹素反查](engines/wall_scan.py) · [档位轮换](engines/coast_sizes.py)

使用[同机互斥](../../tools/README.md#同机验证互斥)。从根目录在 Cpu 下构建 `cargo build --manifest-path xgc/Cargo.toml --locked --release -p xgc-player --example grid_bench`。先清除无关 `XGC_GRID_*` 设置。`$dir` 为新的本地输出目录，`$exe` 指向复制出的独立 Release 程序。以下各组分开执行。归档首行记录实测程序和材质摘要，不假定不同机器的重新构建能得到相同文件摘要。

**设备长测。** 在 Measure 下先跑横移和转向，分别五轮 100 帧加一次 6,000 帧带采集。关闭采集按相反顺序各跑 6,000 帧。再按转向、横移顺序各做一次带采集的长测。保持四级 1024² 阴影和实际 1080p 客户区。短测与无采集长测取各自的 `samples.jsonl`，带采集长测取 `observed.jsonl`。采集需要 Windows 系统目录里的 NVML、单张 NVIDIA 显卡和功率等只读查询支持，归档复算不需要访问硬件。

```powershell
$eng = 'xgc/bench/engines'
$surface = 'xgc/crates/xgc-render/examples/coast'
foreach ($layout in 'interleaved','turn') {
    $env:XGC_GRID_LAYOUT = $layout
    python -B -X utf8 "$eng/window_shadows.py" "$dir/$layout-a-short" $exe --identical --count 32768 --surface $surface --extent 1920x1080
    python -B -X utf8 "$eng/coast_power.py" "$dir/$layout-a-observe" --program $exe --surface $surface
}
foreach ($layout in 'turn','interleaved') {
    $env:XGC_GRID_LAYOUT = $layout
    python -B -X utf8 "$eng/window_shadows.py" "$dir/$layout-b-plain" $exe --identical --long --count 32768 --surface $surface --extent 1920x1080
}
foreach ($layout in 'turn','interleaved') {
    $env:XGC_GRID_LAYOUT = $layout
    python -B -X utf8 "$eng/coast_power.py" "$dir/$layout-c-observe" --program $exe --surface $surface
}
Remove-Item Env:XGC_GRID_LAYOUT
```

25 段各 240 帧，用 26 个单调时间区间夹住系统时钟采样。记录纳秒值，单个区间宽度须 ≤ 2 ms，全程两钟增量之差须 ≤ 5 ms。每段与微秒帧时之和核对，另计最多 240 μs 截断。传感器每次查询结束后等待 250 ms，只纳入完全处于该段的查询，每段至少三次。记录起止系统时间、图形和显存频率、温度、GPU 利用率、显存读写活跃比例与功率。不能把这些低频读数分派到单帧。GPU 通道时间仍只在 GPU 时钟内相减。

**墙面。** 在 Window 下使用[前轮记录](evidence/coast-device-long/)中已固定的 358 个墙面交点，不重新选择有利的帧。每个姿态先核对屏幕颜色，再在包含疑点的帧重绘 1024²、2048²、4096²，核实实际深度图尺寸，最后切回 1024² 并比较全部像素。以 `frames.json` 为首行，紧接 `scan.jsonl` 的全部行存为归档。

```powershell
$env:XGC_GRID_LAYOUT = 'turn'
foreach ($n in 24336,32768) {
    python -B -X utf8 "$eng/coast_turn.py" "$dir/scan-$n" $exe --count $n --surface $surface --wall-scan "xgc/bench/evidence/coast-device-long/wall-$n.jsonl"
}
Remove-Item Env:XGC_GRID_LAYOUT
```

[反查程序](../crates/xgc-player/examples/grid_bench/visibility/scan.rs)沿正交光的近面到远面构造每个纹素中心的射线，在当帧网格上独立求第一个相交三角形。记录持久 ID、模型、中心、交点和未加偏置的投影深度。另从 GPU 深度数组读四个纹素。几何交点不代替光栅化结果。重投影需落回纹素中心的 0.01 纹素以内。邻帧的屏幕射线在对应帧重建，前景命中和背景单列。

**三档独立计时。** 另用 Measure，三档各六轮，每轮各 100 帧，轮换六种排列，每档在每个顺位各两次。每个进程独立预热 24 帧。只改变光源请求的阴影分辨率。计时结束后先核对四级深度实际字节数和相位零颜色，再取统一的 16 张参考图。保存 `sizes.jsonl`。原始结果中的内存峰值包含回读，不能用作稳态显存。

```powershell
foreach ($n in 24336,32768) {
    foreach ($layout in 'interleaved','turn') {
        $env:XGC_GRID_LAYOUT = $layout
        python -B -X utf8 "$eng/coast_sizes.py" "$dir/$layout-$n" --program $exe --count $n --surface $surface --images "$dir/error-$layout-$n.jsonl"
    }
}
Remove-Item Env:XGC_GRID_LAYOUT
```

每个布局、数量各保存一份 `sizes-<布局>-<数量>.jsonl`。每次运行在计时结束后重新按相位零绘制。六轮同档颜色须完全相同。以第一轮的 `.sample` 文件对比 4096²，核对摘要后将四份误差直方图依横移、转向各自先小后大合在 `image-error.jsonl`。1024² 另与固定参考图的全屏误差互证。直方图可复算变化像素、峰值、绝对差和平方差。另存按扫描行从左上角开始遇到的第一个峰值坐标与三档颜色。不能用它们重建原图或推断其他帧。

24,336 体的 2048² 在全部短测中达到逐轮 P99 门槛后，用同一程序在 Measure 下先转向再横移，各独立跑 6,000 帧。用 `--long-2048` 指向相应的三档文件，核实相同的实际分辨率、重合帧工作量、16 幅固定图与 2048² 相位零。归档原始 `samples.jsonl` 为 `long-<布局>-24336.jsonl`。

```powershell
foreach ($layout in 'turn','interleaved') {
    $env:XGC_GRID_LAYOUT = $layout
    python -B -X utf8 "$eng/coast_sizes.py" "$dir/long-$layout" --program $exe --count 24336 --surface $surface --long-2048 "$dir/$layout-24336/sizes.jsonl"
}
Remove-Item Env:XGC_GRID_LAYOUT
```

本次先用 `grid-oj` 测长短帧时和 1024²、4096² 两档几何回放。后用增加 2048² 回放和计时分辨率参数的 `grid-ol` 重做三档几何回放并计时。前者的 `rays-*.jsonl` 与后者的 `scan-*.jsonl` 去掉 2048² 和程序标识后须完全相同。重新构建后可直接复跑完整三档。以下命令在 Cpu 下从归档检查数字、顺序和反例。

```powershell
$data = 'xgc/bench/evidence/coast-texels'
python -B -X utf8 "$eng/coast_power.py" "$data/turn-c-observe.jsonl"
python -B -X utf8 "$eng/wall_scan.py" "$data/scan-32768.jsonl" --count 32768
python -B -X utf8 "$eng/coast_sizes.py" "$data/sizes-turn-32768.jsonl"
python -B -X utf8 "$eng/test_grid.py" GridTests.test_coast_device_clocks_and_uninstrumented_runs GridTests.test_camera_periods_require_aligned_sensor_samples GridTests.test_texel_rays_match_both_programs_and_all_depths GridTests.test_three_shadow_resolutions_match_order_and_images
```

## 完整转向周期与分组粒度

[本轮决策](../../Docs/决策记录.md#完整转向周期与分组粒度) · [原始记录](evidence/coast-cycle/) · [周期和峰值复算](engines/coast_cycle.py)

**输入。** 同机复测时先在各自的 Core 候选中构建 `cargo build --manifest-path xgc/Cargo.toml --locked --release -p xgc-player --example grid_bench`。基线为 `65b2ffa` 的 `grid-on`，每组 8 个实例。转向、横移和设备分段两份候选使用相同代码，分别以 `visibility/cascade.rs` 的 `CASTER_GROUP` 为 4 与 2 编译成 `grid-oo` 和 `grid-op`。计时程序在连续平台的断言修正前构建。复核该反例时，按本文后述的原条件复现失败，`grid-oq` 为仅改断言后的 2 项组。生产路径只保留当次选定值。每步按[同机验证互斥](../../tools/README.md#同机验证互斥)取得对应锁并隔离数据。临时目录和原图不得入库。

**先查几何和画面。** Cpu 下用对应版本运行 `replay_receiver_coverage`，每份候选设置新的 `XGC_RECEIVER_OUTPUT`，命令同[第四级接影范围与中灰墙](#第四级接影范围与中灰墙)。核对投射体矩阵、重建的原序小组、相机逐叶判定与四层投射量。Window 下各自重复两次原墙 `--wall-scan`。32,768 体的额外 `peak.jsonl` 在独立读回时生成，重放相位 0、1、2、3。固定点是历史 2048² 与 4096² 最大通道差的 (1395, 163)，第二条射线随第一个可见模型的局部交点移动。全屏 240 帧回放是第 24～263 步，不能代替这四个姿态。

**连续平台。** 在 Window 下，`XGC_GRID_LAYOUT=terraces`，按 `window_shadows.GRIDS` 的五档逐一执行 `run.run`，使用 `window_shadows.plan(n)`、8 线程、`coast` 表面和 1920 × 1080。分别核对三版每步的 `.cascades` 和 16 张 RGBA。旧条件为 `stats.culled_shadow_instances <= layers.saturating_sub(1) * stats.draws`，两项组 32,768 体在首张 4096² 读回前断言失败。保留 12 张成功读回的摘要，单独用修正版补足 16 张。各档记录在 `platform*.jsonl`。最终 4 项组 `grid-or` 另跑上述五档，再用 `turn` 布局、240 帧和下列两个 `--shadow-size` 档位各重放一次。`final.jsonl` 单列 7 组工作量与 112 张固定图摘要。这里不比较速度。

**整圈计时。** 关闭上述探针。以下从根目录在 Measure 锁下运行，重新核对每步退出码，输出目录须未使用。每个子命令的输出目录独立。每次启动预热 24 帧，短测 240 帧覆盖一个相机周期，动态物体仍逐帧独立运动。每轮反转程序顺序。新旧档位均保留 16 张固定相位图作跨进程核对，另存实际测量尺寸的相位零。

```powershell
$eng = 'xgc/bench/engines'
$surface = 'xgc/crates/xgc-render/examples/coast'
$dir = 'tmp/turn-repeat'
New-Item -ItemType Directory -Path $dir
$on = 'tmp/stone-route/grid-on.exe'
$oo = 'tmp/stone-route/grid-oo.exe'
$op = 'tmp/stone-route/grid-op.exe'
$env:XGC_GRID_LAYOUT = 'turn'
foreach ($n in 24336,32768) {
    $s = if ($n -eq 24336) { 2048 } else { 1024 }
    python -B -X utf8 "$eng/window_shadows.py" "$dir/a-$n" $on $oo $op --count $n --extent 1920x1080 --surface $surface --identical --surface-all --cycle --shadow-size $s
}
foreach ($n in 32768,24336) {
    $s = if ($n -eq 24336) { 2048 } else { 1024 }
    python -B -X utf8 "$eng/window_shadows.py" "$dir/b-$n" $op $on $oo --count $n --extent 1920x1080 --surface $surface --identical --surface-all --cycle --shadow-size $s
}
python -B -X utf8 "$eng/coast_trace.py" "$dir/device4" --programs $on $oo --count 32768 --surface $surface --extent 1920x1080 --cycle --packing --device
python -B -X utf8 "$eng/coast_trace.py" "$dir/device2" --programs $op $on --count 32768 --surface $surface --extent 1920x1080 --cycle --packing --device
$env:XGC_GRID_LAYOUT = 'interleaved'
foreach ($n in 24336,32768) {
    $s = if ($n -eq 24336) { 2048 } else { 1024 }
    python -B -X utf8 "$eng/window_shadows.py" "$dir/move-$n" $oo $op $on --count $n --extent 1920x1080 --surface $surface --identical --surface-all --shadow-size $s
}
$env:XGC_GRID_LAYOUT = 'turn'
foreach ($n in 32768,24336) {
    $s = if ($n -eq 24336) { 2048 } else { 1024 }
    $order = if ($n -eq 32768) { $op, $oo, $on } else { $on, $oo, $op }
    foreach ($program in $order) {
        $out = "$dir/long-$([IO.Path]::GetFileNameWithoutExtension($program))-$n"
        python -B -X utf8 "$eng/window_shadows.py" $out $program --count $n --extent 1920x1080 --surface $surface --identical --long --shadow-size $s
        python -B -X utf8 "$eng/coast_trace.py" "$out/samples.jsonl" --reference "$dir/a-$n/samples.jsonl"
    }
}
Remove-Item Env:XGC_GRID_LAYOUT
```

**显卡状态。** 长测前和长测读回校验后，各执行一次 `nvidia-smi --query-gpu=temperature.gpu,clocks.current.graphics,clocks.current.memory,power.draw,utilization.gpu,memory.free,pstate,driver_version --format=csv,noheader,nounits`。`boundary-*.jsonl` 仅代表进程外的采样时刻，不能替代逐帧频率和设备时间戳。

**离线复核。** Cpu 下读已提交的逐帧记录，命令中的程序名按分组从大到小排列。采集首发顺序由文件头决定。帧时从整数微秒重新计算，检查整圈后半段的实测工作量与长测前缀。分段另列 CPU 筛选和 GPU 各级与主通道时间，不能用诊断进程替换正式测量。

```powershell
$data = 'xgc/bench/evidence/coast-cycle'
python -B -X utf8 "$eng/coast_cycle.py" "$data/a-32768.jsonl" --order grid-on grid-oo grid-op
python -B -X utf8 "$eng/coast_cycle.py" "$data/peak.jsonl" --peak
python -B -X utf8 "$eng/test_grid.py" GridTests.test_turn_cycle_requires_matching_plan_and_short_process GridTests.test_coast_cycle_groups_preserve_shadows_and_visible_pixels GridTests.test_coast_cycle_long_and_straight_controls GridTests.test_coast_terraces_filter_distant_casters GridTests.test_coast_peak_follows_the_same_receiver GridTests.test_coast_final_executable_repeats_measured_work
```

## 第四级接影范围与中灰墙

[实窗记录](evidence/coast-receivers/)和[决策](../../Docs/决策记录.md#第四级接影范围与中灰墙)分开记录图像、正式帧时和设备分段。两版分别使用 `d660b61` 的 `grid-ol.exe`、本次的 `grid-on.exe`。从根目录用 Rust 1.95.0 在各自版本构建 Release 的 `xgc-player --example grid_bench`，另存到本树临时目录。不要把程序或原图入库。下列各组用[同机互斥](../../tools/README.md#同机验证互斥)并隔离游戏数据。每次新建输出目录。

```powershell
$eng = 'xgc/bench/engines'
$surface = 'xgc/crates/xgc-render/examples/coast'
$dir = 'tmp/receivers-repeat'
$old = 'tmp/stone-route/grid-ol.exe'
$exe = 'tmp/stone-route/grid-on.exe'
New-Item -ItemType Directory -Path $dir
```

Cpu 组按上一轮 131 个有疑点的姿态重建实例。必须先逐字节核对投射体矩阵摘要，再统计每个模型的变化。Window 组另跑两次完整转向和六次中灰墙。修改墙面底色只允许出现在独立读回进程。

```powershell
$env:XGC_RECEIVER_OUTPUT = Join-Path (Resolve-Path $dir) 'groups.jsonl'
cargo test --manifest-path xgc/Cargo.toml --release --locked -p xgc-render --lib replay_receiver_coverage -- --ignored
Remove-Item Env:XGC_RECEIVER_OUTPUT
# 切到 Window 组
$env:XGC_GRID_LAYOUT = 'turn'
foreach ($n in 24336,32768) {
    python -B -X utf8 "$eng/coast_turn.py" "$dir/scan-$n" $exe --count $n --surface $surface --wall-scan "xgc/bench/evidence/coast-device-long/wall-$n.jsonl"
    foreach ($s in 1024,2048,4096) {
        python -B -X utf8 "$eng/coast_turn.py" "$dir/grey-$n/$s" $exe --count $n --surface $surface --grey-wall $s
    }
}
Remove-Item Env:XGC_GRID_LAYOUT
```

Cpu 组把各 `scan-数量` 目录的单行 `frames.json` 与 `scan.jsonl` 顺序拼成一份文件。比较原图时对每帧三通道计算与同姿态 4096² 的绝对差和平方差，再计算相邻两帧带符号误差之差的绝对值。保留相机运动，按同一屏幕坐标比较，不能直接等同于观感闪烁。

```powershell
foreach ($n in 24336,32768) {
    Get-Content "$dir/scan-$n/frames.json","$dir/scan-$n/scan.jsonl" | Set-Content -Encoding utf8NoBOM "$dir/scan-$n.jsonl"
    python -B -X utf8 "$eng/receiver_motion.py" "$dir/grey-$n" --count $n --compare "$dir/grey-$n.jsonl"
}
python -B -X utf8 "$eng/receiver_motion.py" $dir
```

Measure 组按下列模式分别测量。每对短测先后顺序逐轮互换，反序组调换首轮起跑顺序。转向用 `turn`，横移改用 `interleaved`。两档数量分别传 24336 和 32768。长测每进程只传一份程序。计时后以对应尺寸复画相位零并保存摘要，再核对统一的四档四相位。设备分段单独运行，不参与帧时签收。

```powershell
$env:XGC_GRID_LAYOUT = 'turn'
$n = 32768
$s = 1024
python -B -X utf8 "$eng/window_shadows.py" "$dir/a-turn-$n" $old $exe --count $n --extent 1920x1080 --identical --surface $surface --surface-all --shadow-size $s
python -B -X utf8 "$eng/window_shadows.py" "$dir/b-turn-$n" $exe $old --count $n --extent 1920x1080 --identical --surface $surface --surface-all --shadow-size $s
python -B -X utf8 "$eng/window_shadows.py" "$dir/long-turn-$n" $exe --count $n --extent 1920x1080 --identical --surface $surface --shadow-size $s --long
python -B -X utf8 "$eng/coast_trace.py" "$dir/trace-turn-$n" --programs $old $exe --surface $surface --count $n --extent 1920x1080 --device --packing
Remove-Item Env:XGC_GRID_LAYOUT
```

在已提交记录上直接复核用 `python -B -X utf8 xgc/bench/engines/test_grid.py GridTests.test_projected_receivers_and_grey_wall_motion GridTests.test_turn_frames_are_excluded_from_timing`。新采集使用当前程序摘要。归档回归固定当次两份程序，不能用重编译后的摘要替换历史数据。

## 转向海岸与多模型相机剔除

[逐帧结果](evidence/turn-camera/) · [实测和取舍](../../Docs/决策记录.md#多模型相机剔除) · [回读工具](engines/coast_turn.py)

两版都使用本节对应提交的 `grid_bench.rs`。基线 `grid-nr.exe` 的渲染库取 `fc9d959`，候选 `grid-ns.exe` 使用本次渲染库。按[同机互斥](../../tools/README.md#同机验证互斥)构建并各保留 Release 二进制。记录文件首行保存程序摘要。以下在仓库根独占 Measure 运行，`$dir` 使用新目录，`$a`、`$b` 分别指向基线与候选。

```powershell
$eng = 'xgc/bench/engines'
$surface = 'xgc/crates/xgc-render/examples/coast'
$env:XGC_GRID_LAYOUT = 'turn'
foreach ($n in 32768,24336) {
    python -B -X utf8 "$eng/coast_trace.py" "$dir/before-$n" --programs $a --device --count $n --surface $surface --extent 1920x1080
    foreach ($exe in $a,$b) {
        $name = [IO.Path]::GetFileNameWithoutExtension($exe)
        python -B -X utf8 "$eng/coast_turn.py" "$dir/frames-$n-$name" $exe --count $n --surface $surface --extent 1920x1080
    }
    python -B -X utf8 "$eng/coast_trace.py" "$dir/device-$n" --programs $a $b --device --count $n --surface $surface --extent 1920x1080
    python -B -X utf8 "$eng/window_shadows.py" "$dir/pair-$n" $a $b --identical --surface-all --count $n --surface $surface --extent 1920x1080
    python -B -X utf8 "$eng/window_shadows.py" "$dir/long-$n" $b --long --identical --count $n --surface $surface --extent 1920x1080
    python -B -X utf8 "$eng/coast_trace.py" "$dir/long-$n/samples.jsonl" --reference "$dir/pair-$n/samples.jsonl"
    python -B -X utf8 "$eng/window_shadows.py" "$dir/reverse-$n" $b $a --identical --surface-all --count $n --surface $surface --extent 1920x1080
    python -B -X utf8 "$eng/window_shadows.py" "$dir/prior-$n" $a --long --identical --count $n --surface $surface --extent 1920x1080
    python -B -X utf8 "$eng/coast_trace.py" "$dir/prior-$n/samples.jsonl" --reference "$dir/reverse-$n/samples.jsonl"
}
$env:XGC_GRID_LAYOUT = 'interleaved'
foreach ($n in 32768,24336) {
    python -B -X utf8 "$eng/window_shadows.py" "$dir/wide-$n" $a $b --identical --surface-all --count $n --surface $surface --extent 1920x1080
    python -B -X utf8 "$eng/window_shadows.py" "$dir/wide-long-$n" $b --long --identical --count $n --surface $surface --extent 1920x1080
    python -B -X utf8 "$eng/coast_trace.py" "$dir/wide-long-$n/samples.jsonl" --reference "$dir/wide-$n/samples.jsonl"
}
Remove-Item Env:XGC_GRID_LAYOUT
python -B -X utf8 "$eng/stability.py" "$dir/control-100000" $a $b --count 100000
foreach ($n in 175000,200000,250000) {
    python -B -X utf8 "$eng/stability.py" "$dir/control-$n" $a $b --count $n --threads 8
}
# 首组 20 万体 P99 五轮都回退，另做五对换序并保留原版长测。
python -B -X utf8 "$eng/stability.py" "$dir/return-200000" $b $a --count 200000 --threads 8
```

转向沿用交错海岸的物体分布、位姿、相机横移和投影。绕 Y 轴的角度按 240 个固定步余弦变化，左右各 40°。主通道按实例计剔除数，方向光另记各级合计绘制与剔除数。240 帧读回在预热 24 帧后开始，只输出图像和工作量，禁止写入正式 CSV。计时任务清除继承的读回开关。同版每个进程的预热、重合的运动帧和末尾 16 个回读位置必须对上。两版主通道允许剔除数不同，阴影工作量和每帧 RGBA 摘要必须相同。

## 本机复跑

在 `xgc/` 执行。将 `--base` 指向同机另一份已检出的 XGC 工作区，保持两边各自的默认目标目录。为便于归因，基线使用独立临时检出。以下命令将当前的 M5 测试及其引用的测试代码复制到该检出，包含脚本分发使用的工作区临时目录实现。构建前逐文件核对内容，确保两端使用同一份探针。不要并行运行其他基准。

```powershell
python -B -X utf8 bench/test_gate.py
$env:CARGO_INCREMENTAL = '0'
$env:CARGO_NET_OFFLINE = 'true'
$probes = python -B -X utf8 bench/gate.py --list-probes
if ($LASTEXITCODE) { throw '探针清单读取失败' }
foreach ($probe in $probes) {
    [void][System.IO.Directory]::CreateDirectory((Split-Path "../../baseline/xgc/$probe" -Parent))
    Copy-Item -LiteralPath $probe -Destination "../../baseline/xgc/$probe" -ErrorAction Stop
}
python -B -X utf8 bench/gate.py --base ../../baseline/xgc
```

2026-12-26 本机试跑 `bce3f3d` 与 `118bb63`，Rust 1.98.1，当时三项 M0 配对中位变化依次为 −0.06%、−1.69%、−3.65%，均处于噪声范围。[原始记录](evidence/118bb63.json)与 CI 分开保存。
